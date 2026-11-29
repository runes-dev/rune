use crate::ast::{BinaryOp, Expr, Function, Item, Stmt};
use std::collections::HashMap;

pub fn emit_ir(items: &[Item]) -> String {
    let mut generator = Generator::default();
    generator.module(items)
}

#[derive(Default)]
struct Generator {
    next: usize,
}

type Env = HashMap<String, String>;

impl Generator {
    fn module(&mut self, items: &[Item]) -> String {
        let mut lines = vec![
            "@rune_fmt = private constant [6 x i8] c\"%lld\\0A\\00\"".to_string(),
            "declare i32 @printf(ptr, ...)".to_string(),
        ];
        for item in items {
            if let Item::Function(function) = item {
                lines.extend(self.function(function));
            }
        }
        let body = items
            .iter()
            .filter_map(|item| match item {
                Item::Stmt(statement) => Some(statement.clone()),
                Item::Function(_) => None,
            })
            .collect::<Vec<_>>();
        lines.extend(self.main(&body));
        lines.join("\n") + "\n"
    }

    fn function(&mut self, function: &Function) -> Vec<String> {
        let name = symbol(&function.name);
        let mut lines = vec![
            format!(
                "define i64 @{name}(i64 %{}) {{",
                sanitize(&function.parameter)
            ),
            "entry:".to_string(),
            "%retval = alloca i64".to_string(),
        ];
        let mut env = Env::from([(
            function.parameter.clone(),
            format!("%{}", sanitize(&function.parameter)),
        )]);
        let exit = self.block("exit");
        let terminated = self.statements(&mut lines, &function.body, &mut env, &exit);
        self.close_function(&mut lines, terminated, &exit);
        lines
    }

    fn main(&mut self, body: &[Stmt]) -> Vec<String> {
        let mut lines = vec![
            "define i64 @main() {".to_string(),
            "entry:".to_string(),
            "%retval = alloca i64".to_string(),
            "store i64 0, ptr %retval".to_string(),
        ];
        let exit = self.block("exit");
        let terminated = self.statements(&mut lines, body, &mut Env::new(), &exit);
        self.close_function(&mut lines, terminated, &exit);
        lines
    }

    fn close_function(&mut self, lines: &mut Vec<String>, terminated: bool, exit: &str) {
        if !terminated {
            lines.push(format!("br label %{exit}"));
        }
        lines.push(format!("{exit}:"));
        let value = self.temp("result");
        lines.push(format!("%{value} = load i64, ptr %retval"));
        lines.push(format!("ret i64 %{value}"));
        lines.push("}".to_string());
    }

    fn statements(
        &mut self,
        lines: &mut Vec<String>,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) -> bool {
        for statement in body {
            match statement {
                Stmt::Return(expr) => {
                    let value = self.expression(lines, expr, env);
                    lines.push(format!("store i64 {value}, ptr %retval"));
                    lines.push(format!("br label %{exit}"));
                    return true;
                }
                Stmt::Expr(expr) => {
                    self.expression(lines, expr, env);
                }
                Stmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let value = self.expression(lines, condition, env);
                    let test = self.temp("test");
                    lines.push(format!("%{test} = icmp ne i64 {value}, 0"));
                    let then_label = self.block("then");
                    let else_label = self.block("else");
                    let merge_label = self.block("merge");
                    lines.push(format!(
                        "br i1 %{test}, label %{then_label}, label %{else_label}"
                    ));
                    self.branch(lines, then_body, env, &then_label, &merge_label, exit);
                    self.branch(lines, else_body, env, &else_label, &merge_label, exit);
                    lines.push(format!("{merge_label}:"));
                }
            }
        }
        false
    }

    fn branch(
        &mut self,
        lines: &mut Vec<String>,
        body: &[Stmt],
        env: &mut Env,
        label: &str,
        merge: &str,
        exit: &str,
    ) {
        lines.push(format!("{label}:"));
        if !self.statements(lines, body, env, exit) {
            lines.push(format!("br label %{merge}"));
        }
    }

    fn expression(&mut self, lines: &mut Vec<String>, expr: &Expr, env: &Env) -> String {
        match expr {
            Expr::Int(value) => value.to_string(),
            Expr::Name(name) => env
                .get(name)
                .cloned()
                .unwrap_or_else(|| panic!("unknown name in codegen: {name}")),
            Expr::Binary { op, left, right } => self.binary(lines, *op, left, right, env),
            Expr::Call { name, arg } => self.call(lines, name, arg, env),
        }
    }

    fn binary(
        &mut self,
        lines: &mut Vec<String>,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        env: &Env,
    ) -> String {
        let left = self.expression(lines, left, env);
        let right = self.expression(lines, right, env);
        let temp = self.temp("op");
        match op {
            BinaryOp::Add => lines.push(format!("%{temp} = add i64 {left}, {right}")),
            BinaryOp::Sub => lines.push(format!("%{temp} = sub i64 {left}, {right}")),
            BinaryOp::Lt => {
                lines.push(format!("%{temp} = icmp slt i64 {left}, {right}"));
                let value = self.temp("bool");
                lines.push(format!("%{value} = zext i1 %{temp} to i64"));
                return format!("%{value}");
            }
        }
        format!("%{temp}")
    }

    fn call(&mut self, lines: &mut Vec<String>, name: &str, arg: &Expr, env: &Env) -> String {
        let value = self.expression(lines, arg, env);
        let temp = self.temp("call");
        if name == "print" {
            lines.push(format!(
                "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_fmt, i64 {value})"
            ));
            "0".to_string()
        } else {
            lines.push(format!(
                "%{temp} = call i64 @rune_{}(i64 {value})",
                sanitize(name)
            ));
            format!("%{temp}")
        }
    }

    fn temp(&mut self, prefix: &str) -> String {
        let value = self.next;
        self.next += 1;
        format!("{prefix}{value}")
    }

    fn block(&mut self, prefix: &str) -> String {
        self.temp(prefix)
    }
}

fn symbol(name: &str) -> String {
    format!("rune_{}", sanitize(name))
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser;

    #[test]
    fn test_emit_ir_declares_the_compiled_function() {
        let items = parser::parse(include_str!("../examples/fib.py")).unwrap();
        assert!(emit_ir(&items).contains("define i64 @rune_fib(i64 %n)"));
    }

    #[test]
    fn test_emit_ir_calls_printf_for_print() {
        let items = parser::parse("print(1)\n").unwrap();
        assert!(emit_ir(&items).contains("call i32 (ptr, ...) @printf"));
    }

    #[test]
    fn test_emit_ir_uses_a_wide_integer_format() {
        let items = parser::parse("print(1)\n").unwrap();
        assert!(emit_ir(&items).contains("c\"%lld\\0A\\00\""));
    }

    #[test]
    fn test_emit_ir_branches_on_a_condition() {
        let source = "def f(n):\n    if n:\n        return 1\n    return 0\n";
        let items = parser::parse(source).unwrap();
        assert!(emit_ir(&items).contains("icmp ne i64"));
    }
}
