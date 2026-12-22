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
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    Dict(Vec<(Value, Value)>),
    Range { start: i64, stop: i64, step: i64 },
    Element(Vec<Node>),
    Instance(Instance),
}

impl Value {
    /// The integer a value stands for when it is used as one, as Python
    /// treats `bool` as a subclass of `int`.
    fn int_value(&self) -> Option<i64> {
        match self {
            Value::Bool(value) => Some(i64::from(*value)),
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }
}

/// Formats a float the way `str()` does in Python.
fn format_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let abs = value.abs();
    if abs != 0.0 && (abs < 1e-4 || abs >= 1e16) {
        let formatted = format!("{value:e}");
        let (mantissa, exponent) = formatted.split_once('e').expect("exponent form");
        let exponent: i32 = exponent.parse().expect("an exponent");
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let text = format!("{value}");
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

/// The length of a range, as Python computes it.
fn range_length(start: i64, stop: i64, step: i64) -> usize {
    if step > 0 {
        if stop > start {
            ((stop - start) as u64).div_ceil(step as u64) as usize
        } else {
            0
        }
    } else if start > stop {
        ((start - stop) as u64).div_ceil((-step) as u64) as usize
    } else {
        0
    }
}

impl Value {
    fn as_int(&self) -> Result<i64, String> {
        self.int_value()
            .ok_or_else(|| "expected integer".to_string())
    }

    /// An int or a float as a float, for mixed arithmetic.
    fn as_float(&self) -> Result<f64, String> {
        match self {
            Value::Bool(value) => Ok(if *value { 1.0 } else { 0.0 }),
            Value::Int(value) => Ok(*value as f64),
            Value::Float(value) => Ok(*value),
            _ => Err("expected number".to_string()),
        }
    }

    fn as_str(&self) -> Result<&str, String> {
        match self {
            Value::Str(text) => Ok(text),
            _ => Err(format!("expected str, got {}", self.type_name())),
        }
    }

    /// The items a `for` loop or a template loop visits.
    fn items(&self) -> Result<Vec<Value>, String> {
        match self {
            Value::List(items) | Value::Tuple(items) => Ok(items.clone()),
            Value::Dict(entries) => Ok(entries.iter().map(|(key, _)| key.clone()).collect()),
            Value::Range { start, stop, step } => Ok((0..range_length(*start, *stop, *step))
                .map(|index| Value::Int(start + index as i64 * step))
                .collect()),
            Value::Str(text) => Ok(text.chars().map(|c| Value::Str(c.to_string())).collect()),
            _ => Err(format!("'{}' object is not iterable", self.display())),
        }
    }

    fn len(&self) -> Result<usize, String> {
        match self {
            Value::Str(text) => Ok(text.chars().count()),
            Value::List(items) | Value::Tuple(items) => Ok(items.len()),
            Value::Dict(entries) => Ok(entries.len()),
            Value::Range { start, stop, step } => Ok(range_length(*start, *stop, *step)),
            _ => Err(format!(
                "object of type '{}' has no len()",
                self.type_name()
            )),
        }
    }

    fn type_name(&self) -> &'static str {
        match self {
            Value::None => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::List(_) => "list",
            Value::Tuple(_) => "tuple",
            Value::Dict(_) => "dict",
            Value::Range { .. } => "range",
            Value::Element(_) => "Element",
            Value::Instance(_) => "object",
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(value) => *value,
            Value::Int(value) => *value != 0,
            Value::Float(value) => *value != 0.0,
            Value::Str(value) => !value.is_empty(),
            Value::List(items) | Value::Tuple(items) => !items.is_empty(),
            Value::Dict(entries) => !entries.is_empty(),
            Value::Range { start, stop, step } => range_length(*start, *stop, *step) != 0,
            Value::Element(nodes) => !nodes.is_empty(),
            Value::Instance(_) => true,
        }
    }

    /// `str(value)`: what `print` writes.
    fn display(&self) -> String {
        match self {
            Value::None => "None".to_string(),
            Value::Bool(value) => {
                if *value {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            Value::Int(value) => value.to_string(),
            Value::Float(value) => format_float(*value),
            Value::Str(value) => value.clone(),
            Value::List(items) => {
                let inner = items.iter().map(Value::repr).collect::<Vec<_>>().join(", ");
                format!("[{inner}]")
            }
            Value::Tuple(items) => {
                let inner = items.iter().map(Value::repr).collect::<Vec<_>>().join(", ");
                if items.len() == 1 {
                    format!("({inner},)")
                } else {
                    format!("({inner})")
                }
            }
            Value::Dict(entries) => {
                let inner = entries
                    .iter()
                    .map(|(key, value)| format!("{}: {}", key.repr(), value.repr()))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{{{inner}}}")
            }
            Value::Range { start, stop, step } => {
                if *step == 1 {
                    format!("range({start}, {stop})")
                } else {
                    format!("range({start}, {stop}, {step})")
                }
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

    /// `repr(value)`: what `print` writes for an item inside a container.
    fn repr(&self) -> String {
        match self {
            Value::Str(text) => python_string_repr(text),
            _ => self.display(),
        }
    }
}

/// `repr` of a Python string: quoted, preferring single quotes.
fn python_string_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut output = String::new();
    output.push(quote);
    for character in text.chars() {
        match character {
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            c if c == quote => {
                output.push('\\');
                output.push(c);
            }
            c => output.push(c),
        }
    }
    output.push(quote);
    output
}

/// How a statement ends: normally, or by leaving its block.
#[derive(Clone, Debug, PartialEq)]
enum Flow {
    Normal,
    Return(Value),
    Break,
    Continue,
}

#[derive(Default)]
pub struct Interpreter {
    functions: HashMap<String, Function>,
    classes: HashMap<String, Class>,
    output: Vec<String>,
    pending: String,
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
                Item::Stmt(statement) => match self.exec(statement, &mut scope)? {
                    Flow::Normal => {}
                    Flow::Break | Flow::Continue => {
                        return Err("'break' outside loop".to_string());
                    }
                    Flow::Return(_) => return Err("'return' outside function".to_string()),
                },
            }
        }
        if !self.pending.is_empty() {
            self.output.push(std::mem::take(&mut self.pending));
        }
        Ok(self.output.clone())
    }

    /// Appends text to stdout, splitting it into lines the way a terminal does.
    fn write(&mut self, text: &str) {
        self.pending.push_str(text);
        while let Some(index) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=index).collect();
            self.output.push(line.trim_end_matches('\n').to_string());
        }
    }

    fn exec(
        &mut self,
        statement: &Stmt,
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        match statement {
            Stmt::Return(value) => Ok(Flow::Return(self.eval(value, local)?)),
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Pass => Ok(Flow::Normal),
            Stmt::Expr(value) => {
                self.eval(value, local)?;
                Ok(Flow::Normal)
            }
            Stmt::Assign { name, value } => {
                let value = self.eval(value, local)?;
                local.insert(name.clone(), value);
                Ok(Flow::Normal)
            }
            Stmt::AugAssign { name, op, value } => {
                let current = local
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("undefined name: {name}"))?;
                let right = self.eval(value, local)?;
                let result = binary_values(*op, &current, &right)?;
                local.insert(name.clone(), result);
                Ok(Flow::Normal)
            }
            Stmt::AssignTargets { targets, value } => {
                let value = self.eval(value, local)?;
                for target in targets {
                    self.assign_target(target, value.clone(), local)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::SetSubscript {
                object,
                index,
                value,
            } => {
                let index = self.eval(index, local)?;
                let value = self.eval(value, local)?;
                set_subscript(local, object, &index, value)?;
                Ok(Flow::Normal)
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
                        Ok(Flow::Normal)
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
            Stmt::For {
                target,
                iterable,
                body,
            } => {
                let items = self.eval(iterable, local)?.items()?;
                for item in items {
                    bind(local, target, item)?;
                    match self.exec_block(body, local)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::While { condition, body } => {
                while self.eval(condition, local)?.truthy() {
                    match self.exec_block(body, local)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                Ok(Flow::Normal)
            }
        }
    }

    fn exec_block(
        &mut self,
        body: &[Stmt],
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        for statement in body {
            let flow = self.exec(statement, local)?;
            if flow != Flow::Normal {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    /// Binds one assignment target, unpacking tuples of names.
    fn assign_target(
        &mut self,
        target: &Expr,
        value: Value,
        local: &mut HashMap<String, Value>,
    ) -> Result<(), String> {
        match target {
            Expr::Name(name) => {
                local.insert(name.clone(), value);
                Ok(())
            }
            Expr::Tuple(targets) => {
                let items = match value {
                    Value::List(items) | Value::Tuple(items) => items,
                    other => {
                        return Err(format!("cannot unpack {}", other.type_name()));
                    }
                };
                if items.len() != targets.len() {
                    return Err(format!(
                        "cannot unpack {} values into {} targets",
                        items.len(),
                        targets.len()
                    ));
                }
                for (target, item) in targets.iter().zip(items) {
                    self.assign_target(target, item, local)?;
                }
                Ok(())
            }
            Expr::Attribute {
                value: object,
                name,
            } => {
                let Expr::Name(object) = &**object else {
                    return Err("unsupported assignment target".to_string());
                };
                match local.get_mut(object) {
                    Some(Value::Instance(instance)) => {
                        instance.fields.insert(name.clone(), value);
                        Ok(())
                    }
                    _ => Err(format!("cannot set {object}.{name}: not an instance")),
                }
            }
            Expr::Subscript {
                value: object,
                index,
            } => {
                let Expr::Name(object) = &**object else {
                    return Err("unsupported assignment target".to_string());
                };
                let index = self.eval(index, local)?;
                set_subscript(local, object, &index, value)
            }
            _ => Err("unsupported assignment target".to_string()),
        }
    }

    fn eval(&mut self, expr: &Expr, local: &HashMap<String, Value>) -> Result<Value, String> {
        match expr {
            Expr::Int(value) => Ok(Value::Int(*value)),
            Expr::Float(value) => Ok(Value::Float(*value)),
            Expr::String(value) => Ok(Value::Str(value.clone())),
            Expr::Tuple(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval(item, local)?);
                }
                Ok(Value::Tuple(values))
            }
            Expr::Dict(entries) => {
                let mut values = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    values.push((self.eval(key, local)?, self.eval(value, local)?));
                }
                Ok(Value::Dict(values))
            }
            Expr::Name(name) => {
                if let Some(value) = local.get(name) {
                    return Ok(value.clone());
                }
                match name.as_str() {
                    "True" => Ok(Value::Bool(true)),
                    "False" => Ok(Value::Bool(false)),
                    "None" => Ok(Value::None),
                    _ => Err(format!("undefined name: {name}")),
                }
            }
            Expr::List(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval(item, local)?);
                }
                Ok(Value::List(values))
            }
            Expr::Binary { op, left, right } => self.binary(*op, left, right, local),
            Expr::And { left, right } => {
                let left = self.eval(left, local)?;
                if left.truthy() {
                    self.eval(right, local)
                } else {
                    Ok(left)
                }
            }
            Expr::Or { left, right } => {
                let left = self.eval(left, local)?;
                if left.truthy() {
                    Ok(left)
                } else {
                    self.eval(right, local)
                }
            }
            Expr::Not(value) => Ok(Value::Bool(!self.eval(value, local)?.truthy())),
            Expr::Subscript { value, index } => {
                let value = self.eval(value, local)?;
                if let Expr::Slice { start, stop, step } = &**index {
                    let start = match start {
                        Some(start) => Some(self.eval(start, local)?.as_int()?),
                        None => None,
                    };
                    let stop = match stop {
                        Some(stop) => Some(self.eval(stop, local)?.as_int()?),
                        None => None,
                    };
                    let step = match step {
                        Some(step) => Some(self.eval(step, local)?.as_int()?),
                        None => None,
                    };
                    return slice(&value, start, stop, step);
                }
                let index = self.eval(index, local)?;
                subscript(&value, &index)
            }
            Expr::Slice { .. } => Err("a slice needs a subscripted value".to_string()),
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
                let items = self.eval(&expression, local)?.items()?;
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
            Flow::Return(Value::Element(nodes)) => rendered.extend(nodes),
            Flow::Return(_) => return Err(format!("component {name} must return an element")),
            Flow::Normal => {}
            Flow::Break | Flow::Continue => {
                return Err(format!("'{name}' used outside a loop"));
            }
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
            Flow::Return(result) => Ok(result),
            Flow::Normal => Ok(Value::None),
            Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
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
        match self.exec_block(&init.body, &mut scope)? {
            Flow::Return(_) => return Err(format!("'return' in __init__ of {}", class.name)),
            Flow::Break | Flow::Continue => {
                return Err("'break' outside loop".to_string());
            }
            Flow::Normal => {}
        }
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
        let left = self.eval(left, local)?;
        let right = self.eval(right, local)?;
        binary_values(op, &left, &right)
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
        if let Some(value) = self.builtin(name, &positional, &keywords)? {
            return Ok(value);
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
            Flow::Return(result) => Ok(result),
            Flow::Normal => Ok(Value::None),
            Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
        }
    }

    /// One builtin function, or `None` when the name is not a builtin.
    fn builtin(
        &mut self,
        name: &str,
        positional: &[Value],
        keywords: &[(String, Value)],
    ) -> Result<Option<Value>, String> {
        let value = match name {
            "print" => {
                let mut separator = " ".to_string();
                let mut end = "\n".to_string();
                for (keyword, value) in keywords {
                    match keyword.as_str() {
                        "sep" => separator = value.as_str()?.to_string(),
                        "end" => end = value.as_str()?.to_string(),
                        other => {
                            return Err(format!(
                                "'{other}' is an invalid keyword argument for print()"
                            ))
                        }
                    }
                }
                let text = positional
                    .iter()
                    .map(Value::display)
                    .collect::<Vec<_>>()
                    .join(&separator);
                self.write(&text);
                self.write(&end);
                Value::None
            }
            "sum" => {
                let [iterable, rest @ ..] = positional else {
                    return Err("sum() takes at least 1 argument".to_string());
                };
                let mut total = match rest {
                    [] => Value::Int(0),
                    [start] => start.clone(),
                    _ => return Err("sum() takes at most 2 arguments".to_string()),
                };
                for item in iterable.items()? {
                    total = binary_values(BinaryOp::Add, &total, &item)?;
                }
                total
            }
            "range" => {
                let numbers: Vec<i64> = positional
                    .iter()
                    .map(Value::as_int)
                    .collect::<Result<_, _>>()
                    .map_err(|_| "range() arguments must be integers".to_string())?;
                let (start, stop, step) = match numbers.as_slice() {
                    [stop] => (0, *stop, 1),
                    [start, stop] => (*start, *stop, 1),
                    [start, stop, step] => (*start, *stop, *step),
                    _ => return Err("range() takes 1 to 3 arguments".to_string()),
                };
                if step == 0 {
                    return Err("range() arg 3 must not be zero".to_string());
                }
                Value::Range { start, stop, step }
            }
            "len" => {
                let [value] = positional else {
                    return Err("len() takes exactly one argument".to_string());
                };
                Value::Int(value.len()? as i64)
            }
            "str" => match positional {
                [] => Value::Str(String::new()),
                [value] => Value::Str(value.display()),
                _ => return Err("str() takes at most 1 argument".to_string()),
            },
            "int" => match positional {
                [] => Value::Int(0),
                [Value::Bool(value)] => Value::Int(i64::from(*value)),
                [Value::Int(value)] => Value::Int(*value),
                [Value::Float(value)] => Value::Int(*value as i64),
                [Value::Str(text)] => Value::Int(
                    text.trim()
                        .parse()
                        .map_err(|_| format!("invalid literal for int(): '{text}'"))?,
                ),
                [value] => return Err(format!("int() cannot convert {}", value.type_name())),
                _ => return Err("int() takes at most 1 argument".to_string()),
            },
            "float" => match positional {
                [] => Value::Float(0.0),
                [Value::Bool(value)] => Value::Float(if *value { 1.0 } else { 0.0 }),
                [Value::Int(value)] => Value::Float(*value as f64),
                [Value::Float(value)] => Value::Float(*value),
                [Value::Str(text)] => Value::Float(
                    text.trim()
                        .parse()
                        .map_err(|_| format!("could not convert string to float: '{text}'"))?,
                ),
                [value] => return Err(format!("float() cannot convert {}", value.type_name())),
                _ => return Err("float() takes at most 1 argument".to_string()),
            },
            "bool" => match positional {
                [] => Value::Bool(false),
                [value] => Value::Bool(value.truthy()),
                _ => return Err("bool() takes at most 1 argument".to_string()),
            },
            "abs" => {
                let [value] = positional else {
                    return Err("abs() takes exactly one argument".to_string());
                };
                match value {
                    Value::Int(value) => Value::Int(value.abs()),
                    Value::Float(value) => Value::Float(value.abs()),
                    other => {
                        return Err(format!("bad operand type for abs(): {}", other.type_name()))
                    }
                }
            }
            "min" | "max" => {
                let items = match positional {
                    [one] => one.items()?,
                    many => many.to_vec(),
                };
                let mut items = items.into_iter();
                let Some(first) = items.next() else {
                    return Err(format!("{name}() arg is an empty sequence"));
                };
                let mut best = first;
                for item in items {
                    let ordering = values_compare(&item, &best)
                        .ok_or_else(|| format!("'{name}' arguments are not comparable"))?;
                    let better = if name == "min" {
                        ordering.is_lt()
                    } else {
                        ordering.is_gt()
                    };
                    if better {
                        best = item;
                    }
                }
                best
            }
            "list" => match positional {
                [] => Value::List(Vec::new()),
                [value] => Value::List(value.items()?),
                _ => return Err("list() takes at most 1 argument".to_string()),
            },
            _ => return Ok(None),
        };
        Ok(Some(value))
    }
}

/// Whether two values are equal, following Python's `==`.
fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::Float(a), Value::Float(b)) => a == b,
        (Value::Int(a), Value::Float(b)) | (Value::Float(b), Value::Int(a)) => *a as f64 == *b,
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| values_equal(x, y))
        }
        (Value::Dict(a), Value::Dict(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| match dict_get(b, key) {
                    Some(other) => values_equal(value, &other),
                    None => false,
                })
        }
        _ => match (left.int_value(), right.int_value()) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        },
    }
}

/// Orders two comparable values, following Python's `<`.
fn values_compare(left: &Value, right: &Value) -> Option<std::cmp::Ordering> {
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::Int(a), Value::Float(b)) => (*a as f64).partial_cmp(b),
        (Value::Float(a), Value::Int(b)) => a.partial_cmp(&(*b as f64)),
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::Str(a), Value::Str(b)) => Some(a.cmp(b)),
        _ => match (left.int_value(), right.int_value()) {
            (Some(a), Some(b)) => Some(a.cmp(&b)),
            _ => None,
        },
    }
}

/// One binary operation with Python semantics.
fn binary_values(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, String> {
    if matches!(op, BinaryOp::In | BinaryOp::NotIn) {
        return mixed_binary(op, left, right);
    }
    let (Some(left_int), Some(right_int)) = (left.int_value(), right.int_value()) else {
        return mixed_binary(op, left, right);
    };
    let (left, right) = (left_int, right_int);
    match op {
        BinaryOp::Add => Ok(Value::Int(left + right)),
        BinaryOp::Sub => Ok(Value::Int(left - right)),
        BinaryOp::Mul => Ok(Value::Int(left * right)),
        BinaryOp::Div => {
            if right == 0 {
                return Err("division by zero".to_string());
            }
            Ok(Value::Float(left as f64 / right as f64))
        }
        BinaryOp::FloorDiv => {
            if right == 0 {
                return Err("integer division by zero".to_string());
            }
            let quotient = left / right;
            let rounds_down = left % right != 0 && (left < 0) != (right < 0);
            Ok(Value::Int(quotient - i64::from(rounds_down)))
        }
        BinaryOp::Mod => {
            if right == 0 {
                return Err("integer modulo by zero".to_string());
            }
            let mut result = left % right;
            if result != 0 && (result < 0) != (right < 0) {
                result += right;
            }
            Ok(Value::Int(result))
        }
        BinaryOp::Pow => {
            if right >= 0 {
                Ok(Value::Int(left.wrapping_pow(right as u32)))
            } else {
                Ok(Value::Float((left as f64).powf(right as f64)))
            }
        }
        BinaryOp::Lt => Ok(Value::Bool(left < right)),
        BinaryOp::Gt => Ok(Value::Bool(left > right)),
        BinaryOp::Le => Ok(Value::Bool(left <= right)),
        BinaryOp::Ge => Ok(Value::Bool(left >= right)),
        BinaryOp::Eq => Ok(Value::Bool(left == right)),
        BinaryOp::Ne => Ok(Value::Bool(left != right)),
        BinaryOp::In | BinaryOp::NotIn => unreachable!("membership is routed to mixed_binary"),
    }
}

/// Arithmetic and comparison when at least one side is not an int.
fn mixed_binary(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, String> {
    match op {
        BinaryOp::Eq => return Ok(Value::Bool(values_equal(left, right))),
        BinaryOp::Ne => return Ok(Value::Bool(!values_equal(left, right))),
        BinaryOp::In | BinaryOp::NotIn => {
            let found = contains(right, left)?;
            let result = if op == BinaryOp::In { found } else { !found };
            return Ok(Value::Bool(result));
        }
        BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge => {
            let ordering = values_compare(left, right).ok_or_else(|| {
                format!(
                    "'{}' not supported between instances of '{}' and '{}'",
                    op_symbol(op),
                    left.display(),
                    right.display()
                )
            })?;
            let result = match op {
                BinaryOp::Lt => ordering.is_lt(),
                BinaryOp::Gt => ordering.is_gt(),
                BinaryOp::Le => ordering.is_le(),
                _ => ordering.is_ge(),
            };
            return Ok(Value::Bool(result));
        }
        BinaryOp::Add => {
            if let (Value::Str(a), Value::Str(b)) = (left, right) {
                return Ok(Value::Str(format!("{a}{b}")));
            }
            if let (Value::List(a), Value::List(b)) = (left, right) {
                let mut items = a.clone();
                items.extend(b.iter().cloned());
                return Ok(Value::List(items));
            }
            let (a, b) = (left.as_float()?, right.as_float()?);
            return Ok(Value::Float(a + b));
        }
        _ => {}
    }
    let left_number = left.as_float()?;
    let right_number = right.as_float()?;
    match op {
        BinaryOp::Sub => Ok(Value::Float(left_number - right_number)),
        BinaryOp::Mul => Ok(Value::Float(left_number * right_number)),
        BinaryOp::Div => {
            if right_number == 0.0 {
                return Err("division by zero".to_string());
            }
            Ok(Value::Float(left_number / right_number))
        }
        BinaryOp::FloorDiv => {
            if right_number == 0.0 {
                return Err("division by zero".to_string());
            }
            Ok(Value::Float((left_number / right_number).floor()))
        }
        BinaryOp::Mod => {
            if right_number == 0.0 {
                return Err("division by zero".to_string());
            }
            Ok(Value::Float(
                left_number - (left_number / right_number).floor() * right_number,
            ))
        }
        BinaryOp::Pow => Ok(Value::Float(left_number.powf(right_number))),
        _ => Err("unsupported operation".to_string()),
    }
}

/// `start:stop:step` normalized the way Python does for a sequence of
/// `length` items.
fn normalize_slice(
    start: Option<i64>,
    stop: Option<i64>,
    step: i64,
    length: i64,
) -> Result<(i64, i64, i64), String> {
    if step == 0 {
        return Err("slice step cannot be zero".to_string());
    }
    let clamp = |value: i64, low: i64, high: i64| value.max(low).min(high);
    let normalize = |value: i64, low: i64, high: i64| {
        clamp(if value < 0 { value + length } else { value }, low, high)
    };
    if step > 0 {
        let start = start.map_or(0, |value| normalize(value, 0, length));
        let stop = stop.map_or(length, |value| normalize(value, 0, length));
        Ok((start, stop, step))
    } else {
        let start = start.map_or(length - 1, |value| normalize(value, -1, length - 1));
        let stop = stop.map_or(-1, |value| normalize(value, -1, length - 1));
        Ok((start, stop, step))
    }
}

/// `value[start:stop:step]` for a list, tuple, string or range.
fn slice(
    value: &Value,
    start: Option<i64>,
    stop: Option<i64>,
    step: Option<i64>,
) -> Result<Value, String> {
    let step = step.unwrap_or(1);
    let length = value.len()? as i64;
    let (from, to, step) = normalize_slice(start, stop, step, length)?;
    let indices: Vec<usize> = {
        let mut indices = Vec::new();
        let mut index = from;
        while (step > 0 && index < to) || (step < 0 && index > to) {
            indices.push(index as usize);
            index += step;
        }
        indices
    };
    match value {
        Value::List(items) => Ok(Value::List(
            indices
                .into_iter()
                .map(|index| items[index].clone())
                .collect(),
        )),
        Value::Tuple(items) => Ok(Value::Tuple(
            indices
                .into_iter()
                .map(|index| items[index].clone())
                .collect(),
        )),
        Value::Str(text) => {
            let characters: Vec<char> = text.chars().collect();
            Ok(Value::Str(
                indices.into_iter().map(|index| characters[index]).collect(),
            ))
        }
        Value::Range {
            start,
            step: range_step,
            ..
        } => Ok(Value::Range {
            start: start + from * range_step,
            stop: start + to * range_step,
            step: range_step * step,
        }),
        _ => Err(format!("'{}' object is not sliceable", value.type_name())),
    }
}

/// Whether `needle` is in `haystack`, for the `in` operator.
fn contains(haystack: &Value, needle: &Value) -> Result<bool, String> {
    match haystack {
        Value::Str(text) => Ok(text.contains(needle.as_str()?)),
        Value::List(items) | Value::Tuple(items) => {
            Ok(items.iter().any(|item| values_equal(item, needle)))
        }
        Value::Dict(entries) => Ok(entries.iter().any(|(key, _)| values_equal(key, needle))),
        Value::Range { start, stop, step } => {
            let needle = needle.as_int()?;
            if *step > 0 {
                Ok(needle >= *start && needle < *stop && (needle - start) % step == 0)
            } else {
                Ok(needle <= *start && needle > *stop && (start - needle) % -step == 0)
            }
        }
        _ => Err(format!(
            "argument of type '{}' is not iterable",
            haystack.type_name()
        )),
    }
}

/// The value for a dict key, following Python equality.
fn dict_get(entries: &[(Value, Value)], key: &Value) -> Option<Value> {
    entries
        .iter()
        .find(|(candidate, _)| values_equal(candidate, key))
        .map(|(_, value)| value.clone())
}

/// `value[index]` with Python's negative index and bounds rules.
fn subscript(value: &Value, index: &Value) -> Result<Value, String> {
    if let Value::Dict(entries) = value {
        return dict_get(entries, index).ok_or_else(|| format!("KeyError: {}", index.repr()));
    }
    let index = index.as_int()?;
    let length = match value {
        Value::List(_) | Value::Tuple(_) | Value::Str(_) | Value::Range { .. } => value.len()?,
        _ => {
            return Err(format!(
                "'{}' object is not subscriptable",
                value.type_name()
            ))
        }
    };
    let position = if index < 0 {
        index + length as i64
    } else {
        index
    };
    if position < 0 || position >= length as i64 {
        return Err("index out of range".to_string());
    }
    let position = position as usize;
    match value {
        Value::List(items) | Value::Tuple(items) => Ok(items[position].clone()),
        Value::Str(text) => Ok(Value::Str(
            text.chars()
                .nth(position)
                .map(String::from)
                .unwrap_or_default(),
        )),
        Value::Range { start, stop, step } => {
            let _ = stop;
            Ok(Value::Int(start + position as i64 * step))
        }
        _ => unreachable!("checked above"),
    }
}

fn op_symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Lt => "<",
        BinaryOp::Gt => ">",
        BinaryOp::Le => "<=",
        BinaryOp::Ge => ">=",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::FloorDiv => "//",
        BinaryOp::Mod => "%",
        BinaryOp::Pow => "**",
        BinaryOp::In => "in",
        BinaryOp::NotIn => "not in",
    }
}

/// Sets `object[index]` in a local list or dict.
fn set_subscript(
    local: &mut HashMap<String, Value>,
    object: &str,
    index: &Value,
    value: Value,
) -> Result<(), String> {
    let container = local
        .get_mut(object)
        .ok_or_else(|| format!("undefined name: {object}"))?;
    match container {
        Value::List(items) => {
            let index = index.as_int()?;
            let length = items.len() as i64;
            let position = if index < 0 { index + length } else { index };
            if position < 0 || position >= length {
                return Err("index out of range".to_string());
            }
            items[position as usize] = value;
            Ok(())
        }
        Value::Dict(entries) => {
            match entries
                .iter_mut()
                .find(|(candidate, _)| values_equal(candidate, index))
            {
                Some(entry) => entry.1 = value,
                None => entries.push((index.clone(), value)),
            }
            Ok(())
        }
        other => Err(format!(
            "'{}' object does not support item assignment",
            other.type_name()
        )),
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
    let items = match value {
        Value::List(items) | Value::Tuple(items) => items,
        _ => return Err(format!("cannot unpack a value into {target}")),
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
    fn test_run_joins_print_arguments_with_sep() {
        assert_eq!(lines("print(1, 2, 3, sep=\"-\")\n"), vec!["1-2-3"]);
    }

    #[test]
    fn test_run_rejects_an_unknown_print_keyword() {
        let source = "print(1, bogus=2)\n";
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
    fn test_run_prints_an_empty_line_without_arguments() {
        assert_eq!(lines("print()\n"), vec![String::new()]);
    }

    #[test]
    fn test_run_keeps_print_end_on_the_same_line() {
        assert_eq!(lines("print(\"a\", end=\"\")\nprint(\"b\")\n"), vec!["ab"]);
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

    #[test]
    fn test_run_executes_a_for_loop_over_a_list() {
        assert_eq!(
            lines("total = 0\nfor value in [1, 2, 3]:\n    total = total + value\nprint(total)\n"),
            vec!["6"]
        );
    }

    #[test]
    fn test_run_executes_a_for_loop_over_range() {
        assert_eq!(
            lines("for i in range(3):\n    print(i)\n"),
            vec!["0", "1", "2"]
        );
    }

    #[test]
    fn test_run_executes_a_while_loop() {
        assert_eq!(
            lines("n = 3\nwhile n:\n    print(n)\n    n = n - 1\n"),
            vec!["3", "2", "1"]
        );
    }

    #[test]
    fn test_run_returns_from_inside_a_loop() {
        assert_eq!(
            lines("def find(values):\n    for value in values:\n        if value > 1:\n            return value\n    return 0\nprint(find([1, 2, 3]))\n"),
            vec!["2"]
        );
    }

    #[test]
    fn test_run_rejects_a_for_loop_over_a_non_iterable() {
        let items = parser::parse("for x in 1:\n    print(x)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_true_division_returns_a_float() {
        assert_eq!(lines("print(10 / 4)\n"), vec!["2.5"]);
        assert_eq!(lines("print(10 / 2)\n"), vec!["5.0"]);
    }

    #[test]
    fn test_run_floor_division_rounds_down() {
        assert_eq!(lines("print(-7 // 2)\n"), vec!["-4"]);
        assert_eq!(lines("print(7 // 2)\n"), vec!["3"]);
    }

    #[test]
    fn test_run_modulo_follows_the_divisor_sign() {
        assert_eq!(lines("print(-7 % 3)\n"), vec!["2"]);
        assert_eq!(lines("print(7 % -3)\n"), vec!["-2"]);
    }

    #[test]
    fn test_run_power_keeps_ints_for_int_exponents() {
        assert_eq!(lines("print(2 ** 10)\n"), vec!["1024"]);
        assert_eq!(lines("print(2 ** -1)\n"), vec!["0.5"]);
    }

    #[test]
    fn test_run_compares_values() {
        assert_eq!(
            lines("print(1 == 1)\nprint(1 != 1)\nprint(2 > 1)\nprint(1 >= 2)\nprint(\"a\" == \"a\")\n"),
            vec!["True", "False", "True", "False", "True"]
        );
    }

    #[test]
    fn test_run_uses_a_bool_as_an_int() {
        assert_eq!(
            lines("print(True + 1)\nprint(int(True))\nprint(True == 1)\n"),
            vec!["2", "1", "True"]
        );
    }

    #[test]
    fn test_run_concatenates_strings() {
        assert_eq!(lines("print(\"a\" + \"b\")\n"), vec!["ab"]);
    }

    #[test]
    fn test_run_formats_floats_like_python() {
        assert_eq!(
            lines("print(1.0)\nprint(0.1 + 0.2)\nprint(1e16)\n"),
            vec!["1.0", "0.30000000000000004", "1e+16"]
        );
    }

    #[test]
    fn test_run_mixes_ints_and_floats() {
        assert_eq!(
            lines("print(1 + 2.5)\nprint(3.0 * 2)\n"),
            vec!["3.5", "6.0"]
        );
    }

    #[test]
    fn test_run_prints_none_for_a_function_without_return() {
        assert_eq!(lines("def f():\n    x = 1\nprint(f())\n"), vec!["None"]);
    }

    #[test]
    fn test_run_len_works_on_strings_lists_and_ranges() {
        assert_eq!(
            lines("print(len(\"abc\"))\nprint(len([1, 2]))\nprint(len(range(5)))\n"),
            vec!["3", "2", "5"]
        );
    }

    #[test]
    fn test_run_converts_between_types() {
        assert_eq!(
            lines("print(str(12))\nprint(int(\"7\"))\nprint(float(2))\nprint(bool(0))\nprint(int(2.9))\n"),
            vec!["12", "7", "2.0", "False", "2"]
        );
    }

    #[test]
    fn run_abs_min_and_max() {
        assert_eq!(
            lines("print(abs(-3))\nprint(min(3, 1, 2))\nprint(max([4, 9, 2]))\n"),
            vec!["3", "1", "9"]
        );
    }

    #[test]
    fn test_run_sums_a_range_with_a_start() {
        assert_eq!(
            lines("print(sum(range(4)))\nprint(sum([1, 2], 10))\nprint(sum([1.5, 2]))\n"),
            vec!["6", "13", "3.5"]
        );
    }

    #[test]
    fn test_run_prints_a_range_like_python() {
        assert_eq!(
            lines("print(range(3))\nprint(range(1, 7, 2))\n"),
            vec!["range(0, 3)", "range(1, 7, 2)"]
        );
    }

    #[test]
    fn test_run_breaks_and_continues_a_loop() {
        assert_eq!(
            lines("for v in [1, 2, 3, 4]:\n    if v == 2:\n        continue\n    if v == 4:\n        break\n    print(v)\n"),
            vec!["1", "3"]
        );
    }

    #[test]
    fn test_run_runs_an_elif_chain() {
        assert_eq!(
            lines("def sign(n):\n    if n < 0:\n        return \"neg\"\n    elif n == 0:\n        return \"zero\"\n    else:\n        return \"pos\"\nfor n in [-2, 0, 3]:\n    print(sign(n))\n"),
            vec!["neg", "zero", "pos"]
        );
    }

    #[test]
    fn test_run_augments_an_assignment() {
        assert_eq!(
            lines("x = 10\nx += 5\nx -= 3\nx *= 2\nx //= 5\nx **= 3\nx %= 7\nprint(x)\n"),
            vec!["1"]
        );
    }

    #[test]
    fn test_run_rejects_an_augmented_assignment_of_an_undefined_name() {
        let items = parser::parse("x += 1\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_and_and_or_return_an_operand() {
        assert_eq!(
            lines(
                "print(1 and 2)\nprint(0 and 2)\nprint(1 or 2)\nprint(0 or 2)\nprint([] or [1])\n"
            ),
            vec!["2", "0", "1", "2", "[1]"]
        );
    }

    #[test]
    fn test_run_not_returns_a_bool() {
        assert_eq!(lines("print(not 1)\nprint(not 0)\n"), vec!["False", "True"]);
    }

    #[test]
    fn test_run_reads_a_subscript() {
        assert_eq!(
            lines("items = [10, 20, 30]\nprint(items[0])\nprint(items[-1])\nprint(\"abc\"[1])\n"),
            vec!["10", "30", "b"]
        );
    }

    #[test]
    fn test_run_rejects_an_out_of_range_subscript() {
        let items = parser::parse("items = [1]\nprint(items[3])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_subscript_of_a_non_sequence() {
        let items = parser::parse("print(1[0])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_leaves_a_loop_with_break_in_while_true() {
        assert_eq!(
            lines("x = 0\nwhile True:\n    x += 1\n    if x > 2:\n        break\nprint(x)\n"),
            vec!["3"]
        );
    }

    #[test]
    fn test_run_rejects_break_outside_a_loop() {
        let items = parser::parse("break\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_reads_and_writes_dict_items() {
        assert_eq!(
            lines("user = {\"name\": \"Ada\"}\nuser[\"age\"] = 36\nprint(user)\nprint(user[\"name\"])\n"),
            vec!["{'name': 'Ada', 'age': 36}", "Ada"]
        );
    }

    #[test]
    fn test_run_rejects_a_missing_dict_key() {
        let items = parser::parse("d = {}\nprint(d[\"k\"])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_writes_a_list_item() {
        assert_eq!(
            lines("items = [1, 2, 3]\nitems[1] = 9\nitems[-1] = 7\nprint(items)\n"),
            vec!["[1, 9, 7]"]
        );
    }

    #[test]
    fn test_run_rejects_an_out_of_range_item_assignment() {
        let items = parser::parse("items = [1]\nitems[2] = 0\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_swaps_with_tuple_unpacking() {
        assert_eq!(
            lines("a, b = 1, 2\na, b = b, a\nprint(a, b)\n"),
            vec!["2 1"]
        );
    }

    #[test]
    fn test_run_assigns_a_chain() {
        assert_eq!(lines("x = y = 10\nprint(x, y)\n"), vec!["10 10"]);
    }

    #[test]
    fn test_run_rejects_unpacking_a_length_mismatch() {
        let items = parser::parse("a, b = [1]\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_membership() {
        assert_eq!(
            lines("print(30 in [10, 20, 30])\nprint(5 not in [10])\nprint(\"Ad\" in \"Ada\")\nprint(2 in range(5))\nprint(\"k\" in {\"k\": 1})\n"),
            vec!["True", "True", "True", "True", "True"]
        );
    }

    #[test]
    fn test_run_indexes_a_tuple() {
        assert_eq!(lines("p = (2, 3)\nprint(p[0], p[-1])\n"), vec!["2 3"]);
    }

    #[test]
    fn test_run_slices_lists_strings_and_tuples() {
        assert_eq!(
            lines("items = [0, 1, 2, 3, 4]\nprint(items[1:3])\nprint(items[::-1])\nprint(items[4:1:-1])\nprint(\"abcdef\"[1:4])\nprint((1, 2, 3)[1:])\n"),
            vec!["[1, 2]", "[4, 3, 2, 1, 0]", "[4, 3, 2]", "bcd", "(2, 3)"]
        );
    }

    #[test]
    fn test_run_slices_a_range() {
        assert_eq!(
            lines("print(range(10)[2:8:2])\nprint(range(10)[::-1])\n"),
            vec!["range(2, 8, 2)", "range(9, -1, -1)"]
        );
    }

    #[test]
    fn test_run_rejects_a_zero_slice_step() {
        let items = parser::parse("print([1, 2][::0])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_reprs_container_items() {
        assert_eq!(
            lines("print([1, \"a\", 2.5, True, None, (1, 2), {\"k\": \"v\"}])\n"),
            vec!["[1, 'a', 2.5, True, None, (1, 2), {'k': 'v'}]"]
        );
    }
}
