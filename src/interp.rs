use crate::ast::{BinaryOp, Class, Expr, Function, Item, Stmt};
use crate::element::{Attribute, AttributeValue, Node, Renderer, TextRenderer};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
struct Instance {
    class: String,
    fields: HashMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Int(i64),
    Str(String),
    List(Vec<Value>),
    Element(Vec<Node>),
    Instance(Instance),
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
            Value::Instance(_) => true,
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
            Value::Element(nodes) => TextRenderer.render(nodes),
            Value::Instance(instance) => {
                let mut fields: Vec<String> = instance
                    .fields
                    .iter()
                    .map(|(name, value)| format!("{name}={}", value.display()))
                    .collect();
                fields.sort();
                format!("{}({})", instance.class, fields.join(", "))
            }
        }
    }
}

#[derive(Default)]
pub struct Interpreter {
    functions: HashMap<String, Function>,
    classes: HashMap<String, Class>,
    output: Vec<String>,
}

impl Interpreter {
    pub fn run(&mut self, items: &[Item]) -> Result<Vec<String>, String> {
        let mut scope = HashMap::new();
        for item in items {
            match item {
                Item::Function(function) => {
                    self.functions
                        .insert(function.name.clone(), function.clone());
                }
                Item::Class(class) => {
                    self.classes.insert(class.name.clone(), class.clone());
                }
                Item::Stmt(statement) => {
                    self.exec(statement, &mut scope)?;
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
            Stmt::SetAttribute {
                object,
                name,
                value,
            } => {
                let value = self.eval(value, local)?;
                match local.get_mut(object) {
                    Some(Value::Instance(instance)) => {
                        instance.fields.insert(name.clone(), value);
                        Ok(None)
                    }
                    _ => Err(format!("cannot set {object}.{name}: not an instance")),
                }
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let body = if self.eval(condition, local)?.truthy() {
                    then_body
                } else {
                    else_body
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
            Expr::Call { name, args } => self.call(name, args, local),
            Expr::Element(nodes) => Ok(Value::Element(self.eval_template(nodes, local)?)),
            Expr::FString(parts) => {
                let mut value = String::new();
                for part in parts {
                    match part {
                        crate::ast::FStringPart::Text(text) => value.push_str(text),
                        crate::ast::FStringPart::Value(expr) => {
                            value.push_str(&self.eval(expr, local)?.display());
                        }
                    }
                }
                Ok(Value::Str(value))
            }
            Expr::MethodCall { object, name, args } => self.method_call(object, name, args, local),
            Expr::Attribute { value, name } => {
                let value = self.eval(value, local)?;
                match value {
                    Value::Instance(instance) => instance
                        .fields
                        .get(name)
                        .cloned()
                        .ok_or_else(|| format!("{}.{name} is not a field", instance.class)),
                    other => Err(format!(
                        "cannot read attribute {name} of {}",
                        other.display()
                    )),
                }
            }
            Expr::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                if self.eval(condition, local)?.truthy() {
                    self.eval(then_value, local)
                } else {
                    self.eval(else_value, local)
                }
            }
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
            Node::Component {
                name,
                props,
                children,
                ..
            } => {
                self.render_component(name, props, children, local, rendered)?;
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
        props: &[Attribute],
        children: &[Node],
        local: &HashMap<String, Value>,
        rendered: &mut Vec<Node>,
    ) -> Result<(), String> {
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("undefined component: {name}"))?;
        let mut scope = HashMap::new();
        for prop in props {
            if !function.parameters.contains(&prop.name) {
                return Err(format!("component {name} has no prop {}", prop.name));
            }
            let value = self.attribute_value(&prop.value, local)?;
            scope.insert(prop.name.clone(), value);
        }
        if !children.is_empty() {
            if !function.parameters.contains(&"children".to_string()) {
                return Err(format!("component {name} has no children parameter"));
            }
            let rendered_children = self.eval_template(children, local)?;
            scope.insert(
                "children".to_string(),
                Value::Str(TextRenderer.render(&rendered_children)),
            );
        }
        match self.exec_block(&function.body, &mut scope)? {
            Some(Value::Element(nodes)) => rendered.extend(nodes),
            Some(_) => return Err(format!("component {name} must return an element")),
            None => {}
        }
        Ok(())
    }

    fn attribute_value(
        &mut self,
        attribute: &Option<AttributeValue>,
        local: &HashMap<String, Value>,
    ) -> Result<Value, String> {
        match attribute {
            None => Ok(Value::Int(1)),
            Some(AttributeValue::Text(text)) => Ok(Value::Str(text.clone())),
            Some(AttributeValue::Expression(source)) => {
                let expression = crate::parser::parse_expression(source)?;
                self.eval(&expression, local)
            }
        }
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

    fn method_call(
        &mut self,
        object: &Expr,
        name: &str,
        args: &[crate::ast::Argument],
        local: &HashMap<String, Value>,
    ) -> Result<Value, String> {
        let Value::Instance(instance) = self.eval(object, local)? else {
            return Err(format!("{name} is not a method of a value"));
        };
        let class = self
            .classes
            .get(&instance.class)
            .cloned()
            .ok_or_else(|| format!("undefined class: {}", instance.class))?;
        let method = class
            .methods
            .iter()
            .find(|method| method.name == name)
            .cloned()
            .ok_or_else(|| format!("{} has no method {name}", class.name))?;
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            values.push(self.eval(&arg.value, local)?);
        }
        if method.parameters.len() != values.len() + 1 {
            return Err(format!(
                "{} expects {} arguments, got {}",
                name,
                method.parameters.len() - 1,
                values.len()
            ));
        }
        let mut scope: HashMap<String, Value> = method
            .parameters
            .iter()
            .skip(1)
            .cloned()
            .zip(values)
            .collect();
        let self_name = method.parameters[0].clone();
        scope.insert(self_name.clone(), Value::Instance(instance));
        match self.exec_block(&method.body, &mut scope)? {
            Some(result) => Ok(result),
            None => Ok(Value::Int(0)),
        }
    }

    fn construct(&mut self, class: &Class, values: Vec<Value>) -> Result<Value, String> {
        let instance = Instance {
            class: class.name.clone(),
            fields: HashMap::new(),
        };
        let Some(init) = class
            .methods
            .iter()
            .find(|method| method.name == "__init__")
            .cloned()
        else {
            if !values.is_empty() {
                return Err(format!("{} takes no arguments", class.name));
            }
            return Ok(Value::Instance(instance));
        };
        let Some(self_name) = init.parameters.first().cloned() else {
            return Err(format!("__init__ of {} needs self", class.name));
        };
        if init.parameters.len() != values.len() + 1 {
            return Err(format!(
                "{} expects {} arguments, got {}",
                class.name,
                init.parameters.len() - 1,
                values.len()
            ));
        }
        let mut scope: HashMap<String, Value> = init
            .parameters
            .iter()
            .skip(1)
            .cloned()
            .zip(values)
            .collect();
        scope.insert(self_name.clone(), Value::Instance(instance));
        self.exec_block(&init.body, &mut scope)?;
        match scope.remove(&self_name) {
            Some(Value::Instance(instance)) => Ok(Value::Instance(instance)),
            _ => Err(format!("__init__ of {} lost self", class.name)),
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
        args: &[crate::ast::Argument],
        local: &HashMap<String, Value>,
    ) -> Result<Value, String> {
        let mut positional = Vec::with_capacity(args.len());
        let mut keywords = Vec::new();
        for arg in args {
            let value = self.eval(&arg.value, local)?;
            match &arg.name {
                Some(name) => keywords.push((name.clone(), value)),
                None => positional.push(value),
            }
        }
        if name == "print" || name == "sum" {
            if !keywords.is_empty() {
                return Err(format!("{name} does not accept keyword arguments"));
            }
            let [value] = positional.as_slice() else {
                return Err(format!("{name} expects one argument"));
            };
            if name == "print" {
                self.output.push(value.display());
                return Ok(Value::Int(0));
            }
            let Value::List(items) = value else {
                return Err("sum expects a list".to_string());
            };
            let mut total = 0i64;
            for item in items {
                total += item.as_int()?;
            }
            return Ok(Value::Int(total));
        }
        if let Some(class) = self.classes.get(name).cloned() {
            return self.construct(&class, positional);
        }
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("undefined function: {name}"))?;
        if positional.len() > function.parameters.len() {
            return Err(format!(
                "{name} expects at most {} arguments, got {}",
                function.parameters.len(),
                positional.len()
            ));
        }
        let mut scope: HashMap<String, Value> = function
            .parameters
            .iter()
            .cloned()
            .zip(positional)
            .collect();
        for (keyword, value) in keywords {
            if !function.parameters.contains(&keyword) {
                return Err(format!("{name} has no parameter {keyword}"));
            }
            if scope.insert(keyword.clone(), value).is_some() {
                return Err(format!("{name} got multiple values for {keyword}"));
            }
        }
        if scope.len() != function.parameters.len() {
            return Err(format!(
                "{name} expects {} arguments, got {}",
                function.parameters.len(),
                scope.len()
            ));
        }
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
    fn test_run_uses_truthiness_in_a_python_condition() {
        let source = "def f(items):\n    if items:\n        return 1\n    else:\n        return 0\nprint(f([]))\nprint(f([1]))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(
            interpreter.run(&items).unwrap(),
            vec!["0".to_string(), "1".to_string()]
        );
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
        assert_eq!(output, vec!["<p>hi</p>".to_string()]);
    }

    #[test]
    fn test_run_renders_attributes() {
        let output = lines(
            "def Input(value):\n    return <input class=\"field\" value={value} disabled />\nprint(Input(\"x\"))\n",
        );
        assert_eq!(
            output,
            vec!["<input class=\"field\" value=\"x\" disabled />".to_string()]
        );
    }

    #[test]
    fn test_run_expands_a_component_without_props() {
        let output = lines(
            "def Badge(ignored):\n    return <b>ok</b>\ndef Panel(ignored):\n    return <div><Badge /></div>\nprint(<Panel />)\n",
        );
        assert_eq!(output, vec!["<div><b>ok</b></div>".to_string()]);
    }

    #[test]
    fn test_run_passes_one_prop_to_a_component() {
        let output =
            lines("def Badge(label):\n    return <b>{label}</b>\nprint(<Badge label=\"x\" />)\n");
        assert_eq!(output, vec!["<b>x</b>".to_string()]);
    }

    #[test]
    fn test_run_passes_a_bare_prop_as_true() {
        let output = lines("def Badge(flag):\n    return <b>{flag}</b>\nprint(<Badge flag />)\n");
        assert_eq!(output, vec!["<b>1</b>".to_string()]);
    }

    #[test]
    fn test_run_rejects_an_unknown_prop_on_a_component() {
        let source =
            "def Badge(label):\n    return <b>{label}</b>\nprint(<Badge label=\"x\" other=\"y\" />)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_binds_a_prop_by_name_to_its_parameter() {
        let output = lines(
            "def Pair(first, second):\n    return <b>{first}{second}</b>\nprint(<Pair second=\"2\" first=\"1\" />)\n",
        );
        assert_eq!(output, vec!["<b>12</b>".to_string()]);
    }

    #[test]
    fn test_run_formats_an_fstring() {
        let output =
            lines("def greet(name):\n    return f\"hi {name}, {1 + 1}\"\nprint(greet(\"x\"))\n");
        assert_eq!(output, vec!["hi x, 2".to_string()]);
    }

    #[test]
    fn test_run_keeps_top_level_assignments() {
        let output = lines("x = 3\nprint(x + 1)\n");
        assert_eq!(output, vec!["4".to_string()]);
    }

    #[test]
    fn test_run_selects_a_conditional_expression() {
        let output =
            lines("def pick(n):\n    return 1 if n else 2\nprint(pick(0))\nprint(pick(1))\n");
        assert_eq!(output, vec!["2".to_string(), "1".to_string()]);
    }

    #[test]
    fn test_run_calls_a_two_parameter_function() {
        let output = lines("def add(a, b):\n    return a + b\nprint(add(2, 3))\n");
        assert_eq!(output, vec!["5".to_string()]);
    }

    #[test]
    fn test_run_binds_keyword_arguments() {
        let output = lines("def sub(a, b):\n    return a - b\nprint(sub(b=1, a=5))\n");
        assert_eq!(output, vec!["4".to_string()]);
    }

    #[test]
    fn test_run_constructs_a_class_and_reads_an_attribute() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\n\nu = User(\"Ada\")\nprint(u.name)\n",
        );
        assert_eq!(output, vec!["Ada".to_string()]);
    }

    #[test]
    fn test_run_reads_an_attribute_in_a_template() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\ndef Badge(user):\n    return <b>{user.name}</b>\nprint(Badge(User(\"Ada\")))\n",
        );
        assert_eq!(output, vec!["<b>Ada</b>".to_string()]);
    }

    #[test]
    fn test_run_calls_a_method() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\n    def label(self):\n        return f\"hi {self.name}\"\n\nu = User(\"Ada\")\nprint(u.label())\n",
        );
        assert_eq!(output, vec!["hi Ada".to_string()]);
    }

    #[test]
    fn test_run_displays_an_instance() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\nprint(User(\"Ada\"))\n",
        );
        assert_eq!(output, vec!["User(name=Ada)".to_string()]);
    }

    #[test]
    fn test_run_constructs_a_class_without_init() {
        let output =
            lines("class Empty:\n    def value(self):\n        return 1\ne = Empty()\nprint(1)\n");
        assert_eq!(output, vec!["1".to_string()]);
    }

    #[test]
    fn test_run_uses_an_instance_as_true() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\nu = User(\"Ada\")\nif u:\n    print(1)\n",
        );
        assert_eq!(output, vec!["1".to_string()]);
    }

    #[test]
    fn test_run_rejects_an_unknown_attribute() {
        let source = "class User:\n    def __init__(self, name):\n        self.name = name\nprint(User(\"Ada\").missing)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_attribute_on_a_non_instance() {
        let source = "x = 1\nprint(x.name)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_setting_an_attribute_on_a_non_instance() {
        let source = "x = 1\nx.name = 2\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_constructor_with_the_wrong_arguments() {
        let source =
            "class User:\n    def __init__(self, name):\n        self.name = name\nUser()\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_arguments_for_a_class_without_init() {
        let source = "class Empty:\n    def value(self):\n        return 1\nEmpty(1)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_init_without_self() {
        let source = "class User:\n    def __init__():\n        return 1\nUser()\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_init_that_rebinds_self() {
        let source = "class User:\n    def __init__(self):\n        self = 1\nUser()\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_unknown_keyword() {
        let source = "def sub(a, b):\n    return a - b\nprint(sub(a=1, c=2))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_duplicate_argument() {
        let source = "def sub(a, b):\n    return a - b\nprint(sub(1, a=2))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_too_many_positional_arguments() {
        let source = "def sub(a, b):\n    return a - b\nprint(sub(1, 2, 3))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_keyword_on_print() {
        let source = "print(1, sep=\"-\")\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_calls_a_function_with_no_arguments() {
        let output = lines("def answer():\n    return 42\nprint(answer())\n");
        assert_eq!(output, vec!["42".to_string()]);
    }

    #[test]
    fn test_run_rejects_a_wrong_argument_count() {
        let source = "def add(a, b):\n    return a + b\nprint(add(2))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_print_without_an_argument() {
        let source = "print()\n";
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
        assert_eq!(output, vec![String::new()]);
    }

    #[test]
    fn test_run_renders_the_then_branch_of_a_template_condition() {
        let output = lines(
            "def Badge(active):\n    return <span>{ if active: <b>on</b> else: <i>off</i> }</span>\nprint(Badge(1))\nprint(Badge(0))\n",
        );
        assert_eq!(
            output,
            vec![
                "<span><b>on</b></span>".to_string(),
                "<span><i>off</i></span>".to_string()
            ]
        );
    }

    #[test]
    fn test_run_repeats_a_loop_body() {
        let output = lines(
            "def Items(items):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\nprint(Items([1, 2]))\n",
        );
        assert_eq!(output, vec!["<ul><li>1</li><li>2</li></ul>".to_string()]);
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
