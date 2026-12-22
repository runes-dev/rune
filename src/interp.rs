use crate::ast::{BinaryOp, Expr, Function, Item, Stmt};
use crate::element::{Attribute, AttributeValue, Node};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Int(i64),
    Str(String),
    List(Vec<Value>),
    Element(Vec<Node>),
}

impl Value {
    fn as_int(&self) -> Result<i64, String> {
        match self {
            Value::Int(value) => Ok(*value),
            _ => Err("expected integer".to_string()),
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Value::Int(value) => *value != 0,
            Value::Str(value) => !value.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Element(nodes) => !nodes.is_empty(),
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
            Value::Element(nodes) => crate::element::to_json(nodes),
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
            Expr::Element(nodes) => Ok(Value::Element(self.eval_template(nodes, local)?)),
        }
    }

    fn eval_template(
        &mut self,
        nodes: &[Node],
        local: &HashMap<String, Value>,
    ) -> Result<Vec<Node>, String> {
        let mut rendered = Vec::new();
        for node in nodes {
            self.eval_node(node, local, &mut rendered)?;
        }
        Ok(rendered)
    }

    fn eval_node(
        &mut self,
        node: &Node,
        local: &HashMap<String, Value>,
        rendered: &mut Vec<Node>,
    ) -> Result<(), String> {
        match node {
            Node::Text { .. } => rendered.push(node.clone()),
            Node::Element {
                tag,
                attributes,
                children,
                position,
            } => {
                let attributes = self.eval_attributes(attributes, local)?;
                let children = self.eval_template(children, local)?;
                rendered.push(Node::Element {
                    tag: tag.clone(),
                    attributes,
                    children,
                    position: *position,
                });
            }
            Node::Component { name, props, .. } => {
                let values = self.eval_props(props, local)?;
                self.render_component(name, &values, rendered)?;
            }
            Node::Expression { source, position } => {
                let expression = crate::parser::parse_expression(source)?;
                let value = self.eval(&expression, local)?;
                rendered.push(Node::Text {
                    value: value.display(),
                    position: *position,
                });
            }
            Node::Condition {
                condition,
                then_body,
                else_body,
                ..
            } => {
                let expression = crate::parser::parse_expression(condition)?;
                let branch = if self.eval(&expression, local)?.truthy() {
                    then_body
                } else {
                    else_body
                };
                rendered.extend(self.eval_template(branch, local)?);
            }
            Node::Loop {
                target,
                iterable,
                body,
                ..
            } => {
                let expression = crate::parser::parse_expression(iterable)?;
                let Value::List(items) = self.eval(&expression, local)? else {
                    return Err("a loop needs a list".to_string());
                };
                for item in items {
                    let mut scope = local.clone();
                    bind(&mut scope, target, item)?;
                    rendered.extend(self.eval_template(body, &scope)?);
                }
            }
        }
        Ok(())
    }

    fn render_component(
        &mut self,
        name: &str,
        values: &[Value],
        rendered: &mut Vec<Node>,
    ) -> Result<(), String> {
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("undefined component: {name}"))?;
        let mut scope = HashMap::new();
        match values {
            [] => {}
            [value] => {
                scope.insert(function.parameter.clone(), value.clone());
            }
            _ => return Err(format!("component {name} takes at most one prop")),
        }
        match self.exec_block(&function.body, &mut scope)? {
            Some(Value::Element(nodes)) => rendered.extend(nodes),
            Some(_) => return Err(format!("component {name} must return an element")),
            None => {}
        }
        Ok(())
    }

    fn eval_attributes(
        &mut self,
        attributes: &[Attribute],
        local: &HashMap<String, Value>,
    ) -> Result<Vec<Attribute>, String> {
        let mut evaluated = Vec::with_capacity(attributes.len());
        for attribute in attributes {
            let value = match &attribute.value {
                None => None,
                Some(AttributeValue::Text(text)) => Some(AttributeValue::Text(text.clone())),
                Some(AttributeValue::Expression(source)) => {
                    let expression = crate::parser::parse_expression(source)?;
                    let value = self.eval(&expression, local)?;
                    Some(AttributeValue::Text(value.display()))
                }
            };
            evaluated.push(Attribute {
                name: attribute.name.clone(),
                value,
            });
        }
        Ok(evaluated)
    }

    fn eval_props(
        &mut self,
        props: &[Attribute],
        local: &HashMap<String, Value>,
    ) -> Result<Vec<Value>, String> {
        let mut values = Vec::with_capacity(props.len());
        for prop in props {
            let value = match &prop.value {
                None => Value::Int(1),
                Some(AttributeValue::Text(text)) => Value::Str(text.clone()),
                Some(AttributeValue::Expression(source)) => {
                    let expression = crate::parser::parse_expression(source)?;
                    self.eval(&expression, local)?
                }
            };
            values.push(value);
        }
        Ok(values)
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

fn bind(scope: &mut HashMap<String, Value>, target: &str, value: Value) -> Result<(), String> {
    let targets: Vec<&str> = target
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    if targets.len() <= 1 {
        scope.insert(target.trim().to_string(), value);
        return Ok(());
    }
    let Value::List(items) = value else {
        return Err(format!("cannot unpack a value into {target}"));
    };
    if items.len() != targets.len() {
        return Err(format!(
            "cannot unpack {} values into {target}",
            items.len()
        ));
    }
    for (name, item) in targets.into_iter().zip(items) {
        scope.insert(name.to_string(), item);
    }
    Ok(())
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

    fn lines(source: &str) -> Vec<String> {
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        interpreter.run(&items).unwrap()
    }

    #[test]
    fn test_run_renders_an_element() {
        let output =
            lines("def Greeting(label):\n    return <p>{label}</p>\nprint(Greeting(\"hi\"))\n");
        assert_eq!(
            output,
            vec![
                "[{\"kind\":\"element\",\"tag\":\"p\",\"attributes\":[],\"children\":[{\"kind\":\"text\",\"value\":\"hi\",\"position\":{\"line\":2,\"column\":15}}],\"position\":{\"line\":2,\"column\":12}}]"
                    .to_string()
            ]
        );
    }

    #[test]
    fn test_run_renders_attributes() {
        let output = lines(
            "def Input(value):\n    return <input class=\"field\" value={value} disabled />\nprint(Input(\"x\"))\n",
        );
        let rendered = &output[0];
        assert!(rendered
            .contains("\"name\":\"class\",\"value\":{\"kind\":\"text\",\"value\":\"field\"}"));
        assert!(
            rendered.contains("\"name\":\"value\",\"value\":{\"kind\":\"text\",\"value\":\"x\"}")
        );
        assert!(rendered.contains("\"name\":\"disabled\",\"value\":null"));
    }

    #[test]
    fn test_run_expands_a_component_without_props() {
        let output = lines(
            "def Badge(ignored):\n    return <b>ok</b>\ndef Panel(ignored):\n    return <div><Badge /></div>\nprint(<Panel />)\n",
        );
        let rendered = &output[0];
        assert!(rendered.contains("\"tag\":\"div\""));
        assert!(rendered.contains("\"tag\":\"b\""));
        assert!(rendered.contains("\"value\":\"ok\""));
    }

    #[test]
    fn test_run_passes_one_prop_to_a_component() {
        let output =
            lines("def Badge(label):\n    return <b>{label}</b>\nprint(<Badge label=\"x\" />)\n");
        assert!(output[0].contains("\"value\":\"x\""));
    }

    #[test]
    fn test_run_passes_a_bare_prop_as_true() {
        let output =
            lines("def Badge(flag):\n    return <b>{flag}</b>\nprint(<Badge disabled />)\n");
        assert!(output[0].contains("\"value\":\"1\""));
    }

    #[test]
    fn test_run_rejects_two_props_on_a_component() {
        let source = "def Badge(label):\n    return <b>{label}</b>\nprint(<Badge a={1} b={2} />)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_component_that_returns_a_number() {
        let source = "def Badge(ignored):\n    return 1\nprint(<Badge />)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_undefined_component() {
        let source = "print(<Missing />)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_renders_nothing_when_a_component_returns_nothing() {
        let output = lines("def Badge(ignored):\n    x = 1\nprint(<Badge />)\n");
        assert_eq!(output, vec!["[]".to_string()]);
    }

    #[test]
    fn test_run_renders_the_then_branch_of_a_template_condition() {
        let output = lines(
            "def Badge(active):\n    return <span>{ if active: <b>on</b> else: <i>off</i> }</span>\nprint(Badge(1))\nprint(Badge(0))\n",
        );
        assert!(output[0].contains("\"tag\":\"b\""));
        assert!(output[0].contains("\"value\":\"on\""));
        assert!(output[1].contains("\"tag\":\"i\""));
        assert!(output[1].contains("\"value\":\"off\""));
    }

    #[test]
    fn test_run_repeats_a_loop_body() {
        let output = lines(
            "def Items(items):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\nprint(Items([1, 2]))\n",
        );
        let rendered = &output[0];
        assert_eq!(rendered.matches("\"tag\":\"li\"").count(), 2);
        assert!(rendered.contains("\"value\":\"1\""));
        assert!(rendered.contains("\"value\":\"2\""));
    }

    #[test]
    fn test_run_rejects_a_loop_over_a_non_list() {
        let source = "def Items(items):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\nprint(Items(1))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_undefined_name_in_an_element() {
        let source = "print(<p>{missing}</p>)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_element_where_an_integer_is_expected() {
        let source = "print(1 + <p>x</p>)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_truthy_follows_python() {
        assert!(!Value::Int(0).truthy());
        assert!(Value::Int(1).truthy());
        assert!(!Value::Str(String::new()).truthy());
        assert!(Value::Str("x".to_string()).truthy());
        assert!(!Value::List(Vec::new()).truthy());
        assert!(Value::List(vec![Value::Int(1)]).truthy());
        assert!(!Value::Element(Vec::new()).truthy());
        assert!(Value::Element(vec![Node::Text {
            value: "x".to_string(),
            position: crate::element::Position::new(1, 1),
        }])
        .truthy());
    }

    #[test]
    fn test_bind_keeps_a_single_target() {
        let mut scope = HashMap::new();
        bind(&mut scope, "item", Value::Int(3)).unwrap();
        assert_eq!(scope.get("item"), Some(&Value::Int(3)));
    }

    #[test]
    fn test_bind_unpacks_a_list() {
        let mut scope = HashMap::new();
        bind(
            &mut scope,
            "a, b",
            Value::List(vec![Value::Int(1), Value::Int(2)]),
        )
        .unwrap();
        assert_eq!(scope.get("a"), Some(&Value::Int(1)));
        assert_eq!(scope.get("b"), Some(&Value::Int(2)));
    }

    #[test]
    fn test_bind_rejects_a_non_list() {
        let mut scope = HashMap::new();
        assert!(bind(&mut scope, "a, b", Value::Int(1)).is_err());
    }

    #[test]
    fn test_bind_rejects_a_length_mismatch() {
        let mut scope = HashMap::new();
        assert!(bind(&mut scope, "a, b", Value::List(vec![Value::Int(1)])).is_err());
    }
}
