use crate::ast::{BinaryOp, Expr, Function, Item, Stmt};
use std::collections::HashMap;
use std::rc::Rc;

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

#[derive(Clone, Debug)]
enum Op {
    Int(i64),
    Str(u32),
    List(u32),
    Load(u32),
    Store(u32),
    Add,
    Sub,
    Lt,
    Call(u32),
    Print,
    Sum,
    Pop,
    Return,
    JumpIfZero(u32),
    Jump(u32),
}

#[derive(Debug)]
struct Code {
    instructions: Vec<Op>,
    constants: Vec<String>,
    names: Vec<String>,
    slots: usize,
}

#[derive(Debug)]
struct CompiledFunction {
    code: Rc<Code>,
}

#[derive(Default)]
pub struct Interpreter {
    functions: HashMap<String, Rc<CompiledFunction>>,
    output: Vec<String>,
}

struct Frame {
    code: Rc<Code>,
    ip: usize,
    slot_base: usize,
    stack_base: usize,
}

struct Compiler {
    instructions: Vec<Op>,
    constants: Vec<String>,
    constant_index: HashMap<String, u32>,
    names: Vec<String>,
    slots: HashMap<String, u32>,
    slot_count: usize,
}

impl Compiler {
    fn new() -> Self {
        Self {
            instructions: Vec::new(),
            constants: Vec::new(),
            constant_index: HashMap::new(),
            names: Vec::new(),
            slots: HashMap::new(),
            slot_count: 0,
        }
    }

    fn constant(&mut self, value: &str) -> u32 {
        if let Some(index) = self.constant_index.get(value) {
            return *index;
        }
        let index = self.constants.len() as u32;
        self.constants.push(value.to_string());
        self.constant_index.insert(value.to_string(), index);
        index
    }

    fn slot(&mut self, name: &str) -> u32 {
        if let Some(slot) = self.slots.get(name) {
            return *slot;
        }
        let slot = self.slot_count as u32;
        self.slot_count += 1;
        self.names.push(name.to_string());
        self.slots.insert(name.to_string(), slot);
        slot
    }

    fn emit(&mut self, op: Op) -> usize {
        self.instructions.push(op);
        self.instructions.len() - 1
    }

    fn compile_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Int(value) => {
                self.emit(Op::Int(*value));
            }
            Expr::String(value) => {
                let index = self.constant(value);
                self.emit(Op::Str(index));
            }
            Expr::Name(name) => {
                let slot = self.slot(name);
                self.emit(Op::Load(slot));
            }
            Expr::List(items) => {
                for item in items {
                    self.compile_expr(item);
                }
                self.emit(Op::List(items.len() as u32));
            }
            Expr::Binary { op, left, right } => {
                self.compile_expr(left);
                self.compile_expr(right);
                match op {
                    BinaryOp::Add => self.emit(Op::Add),
                    BinaryOp::Sub => self.emit(Op::Sub),
                    BinaryOp::Lt => self.emit(Op::Lt),
                };
            }
            Expr::Call { name, arg } => {
                self.compile_expr(arg);
                match name.as_str() {
                    "print" => {
                        self.emit(Op::Print);
                    }
                    "sum" => {
                        self.emit(Op::Sum);
                    }
                    _ => {
                        let index = self.constant(name);
                        self.emit(Op::Call(index));
                    }
                }
            }
        }
    }

    fn compile_stmt(&mut self, statement: &Stmt) {
        match statement {
            Stmt::Return(value) => {
                self.compile_expr(value);
                self.emit(Op::Return);
            }
            Stmt::Expr(value) => {
                self.compile_expr(value);
                self.emit(Op::Pop);
            }
            Stmt::Assign { name, value } => {
                self.compile_expr(value);
                let slot = self.slot(name);
                self.emit(Op::Store(slot));
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                self.compile_expr(condition);
                let branch = self.emit(Op::JumpIfZero(0));
                for statement in then_body {
                    self.compile_stmt(statement);
                }
                let end = self.emit(Op::Jump(0));
                let else_start = self.instructions.len() as u32;
                self.patch(branch, else_start);
                for statement in else_body {
                    self.compile_stmt(statement);
                }
                let end_target = self.instructions.len() as u32;
                self.patch(end, end_target);
            }
        }
    }

    fn patch(&mut self, index: usize, target: u32) {
        match &mut self.instructions[index] {
            Op::JumpIfZero(value) | Op::Jump(value) => *value = target,
            _ => unreachable!(),
        }
    }

    fn finish(self) -> Code {
        Code {
            instructions: self.instructions,
            constants: self.constants,
            names: self.names,
            slots: self.slot_count,
        }
    }
}

fn compile_function(function: &Function) -> CompiledFunction {
    let mut compiler = Compiler::new();
    compiler.slot(&function.parameter);
    for statement in &function.body {
        compiler.compile_stmt(statement);
    }
    CompiledFunction {
        code: Rc::new(compiler.finish()),
    }
}

fn compile_statement(statement: &Stmt) -> Code {
    let mut compiler = Compiler::new();
    compiler.compile_stmt(statement);
    compiler.finish()
}

impl Interpreter {
    pub fn run(&mut self, items: &[Item]) -> Result<Vec<String>, String> {
        for item in items {
            match item {
                Item::Function(function) => {
                    let compiled = compile_function(function);
                    self.functions
                        .insert(function.name.clone(), Rc::new(compiled));
                }
                Item::Stmt(statement) => {
                    let code = Rc::new(compile_statement(statement));
                    self.execute(code)?;
                }
            }
        }
        Ok(std::mem::take(&mut self.output))
    }

    fn execute(&mut self, entry: Rc<Code>) -> Result<Option<Value>, String> {
        let slot_count = entry.slots;
        let mut frames = vec![Frame {
            code: entry,
            ip: 0,
            slot_base: 0,
            stack_base: 0,
        }];
        let mut code = frames[0].code.clone();
        let mut ip = 0usize;
        let mut slot_base = 0usize;
        let mut slots: Vec<Option<Value>> = vec![None; slot_count];
        let mut stack: Vec<Value> = Vec::new();
        loop {
            if ip >= code.instructions.len() {
                if frames.len() == 1 {
                    return Ok(None);
                }
                let frame = frames.pop().unwrap();
                slots.truncate(frame.slot_base);
                stack.truncate(frame.stack_base);
                stack.push(Value::Int(0));
                let parent = frames.last().unwrap();
                code = parent.code.clone();
                ip = parent.ip;
                slot_base = parent.slot_base;
                continue;
            }
            match code.instructions[ip].clone() {
                Op::Int(value) => {
                    stack.push(Value::Int(value));
                    ip += 1;
                }
                Op::Str(index) => {
                    stack.push(Value::Str(code.constants[index as usize].clone()));
                    ip += 1;
                }
                Op::List(count) => {
                    let start = stack.len() - count as usize;
                    let items = stack.split_off(start);
                    stack.push(Value::List(items));
                    ip += 1;
                }
                Op::Load(slot) => match slots[slot_base + slot as usize].clone() {
                    Some(value) => {
                        stack.push(value);
                        ip += 1;
                    }
                    None => return Err(format!("undefined name: {}", code.names[slot as usize])),
                },
                Op::Store(slot) => {
                    let value = stack.pop().unwrap();
                    slots[slot_base + slot as usize] = Some(value);
                    ip += 1;
                }
                Op::Add => {
                    let right = stack.pop().unwrap().as_int()?;
                    let left = stack.pop().unwrap().as_int()?;
                    stack.push(Value::Int(left + right));
                    ip += 1;
                }
                Op::Sub => {
                    let right = stack.pop().unwrap().as_int()?;
                    let left = stack.pop().unwrap().as_int()?;
                    stack.push(Value::Int(left - right));
                    ip += 1;
                }
                Op::Lt => {
                    let right = stack.pop().unwrap().as_int()?;
                    let left = stack.pop().unwrap().as_int()?;
                    stack.push(Value::Int(i64::from(left < right)));
                    ip += 1;
                }
                Op::Call(index) => {
                    let value = stack.pop().unwrap();
                    let name = &code.constants[index as usize];
                    let function = self
                        .functions
                        .get(name)
                        .cloned()
                        .ok_or_else(|| format!("undefined function: {name}"))?;
                    let stack_base = stack.len();
                    let new_base = slots.len();
                    slots.resize(new_base + function.code.slots, None);
                    slots[new_base] = Some(value);
                    frames.last_mut().unwrap().ip = ip + 1;
                    frames.push(Frame {
                        code: function.code.clone(),
                        ip: 0,
                        slot_base: new_base,
                        stack_base,
                    });
                    code = function.code.clone();
                    ip = 0;
                    slot_base = new_base;
                }
                Op::Print => {
                    let value = stack.pop().unwrap();
                    self.output.push(value.display());
                    stack.push(Value::Int(0));
                    ip += 1;
                }
                Op::Sum => {
                    let value = stack.pop().unwrap();
                    let Value::List(items) = value else {
                        return Err("sum expects a list".to_string());
                    };
                    let mut total = 0i64;
                    for item in items {
                        total += item.as_int()?;
                    }
                    stack.push(Value::Int(total));
                    ip += 1;
                }
                Op::Pop => {
                    stack.pop();
                    ip += 1;
                }
                Op::Return => {
                    let value = stack.pop().unwrap_or(Value::Int(0));
                    if frames.len() == 1 {
                        return Ok(Some(value));
                    }
                    let frame = frames.pop().unwrap();
                    slots.truncate(frame.slot_base);
                    stack.truncate(frame.stack_base);
                    stack.push(value);
                    let parent = frames.last().unwrap();
                    code = parent.code.clone();
                    ip = parent.ip;
                    slot_base = parent.slot_base;
                }
                Op::JumpIfZero(target) => {
                    let value = stack.pop().unwrap().as_int()?;
                    ip = if value == 0 { target as usize } else { ip + 1 };
                }
                Op::Jump(target) => ip = target as usize,
            }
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

    #[test]
    fn test_run_prints_a_string() {
        let items = parser::parse("print(\"hello\")\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["hello".to_string()]);
    }

    #[test]
    fn test_run_sums_a_list() {
        let items = parser::parse("print(sum([1, 2, 3]))\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["6".to_string()]);
    }

    #[test]
    fn test_run_assigns_and_reads_a_local() {
        let source = "def f(n):\n    x = n\n    return x\nprint(f(4))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["4".to_string()]);
    }

    #[test]
    fn test_run_branches_without_returning() {
        let source = "def f(n):\n    if n:\n        x = 1\n    else:\n        x = 2\n    return x\nprint(f(1))\nprint(f(0))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(
            interpreter.run(&items).unwrap(),
            vec!["1".to_string(), "2".to_string()]
        );
    }

    #[test]
    fn test_run_reports_undefined_function() {
        let items = parser::parse("print(missing(1))\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_returns_zero_when_a_function_falls_through() {
        let source = "def f(n):\n    n\nprint(f(2))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["0".to_string()]);
    }
}
