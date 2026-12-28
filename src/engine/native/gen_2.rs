use super::*;

impl Generator {
    /// Short-circuit `and`/`or` that returns the operand Python returns.
    /// Only uniform bool or int operands lower natively; mixed types and
    /// strings/lists decline to the interpreter through `try_emit_ir`.
    pub fn short_circuit(
        &mut self,
        lines: &mut Vec<String>,
        is_and: bool,
        left: &Expr,
        right: &Expr,
        env: &mut Env,
    ) -> CgValue {
        let lhs = self.expression(lines, left, env);
        let lhs_i = lhs.as_int();
        let lhs_test = self.temp("logictest");
        lines.push(format!("%{lhs_test} = icmp ne i64 {lhs_i}, 0"));
        let rhs_label = self.block("logic_rhs");
        let merge_label = self.block("logic_merge");
        let slot = self.temp("logicval");
        lines.push(format!("%{slot} = alloca i64"));
        lines.push(format!("store i64 {lhs_i}, ptr %{slot}"));
        if is_and {
            lines.push(format!(
                "br i1 %{lhs_test}, label %{rhs_label}, label %{merge_label}"
            ));
        } else {
            lines.push(format!(
                "br i1 %{lhs_test}, label %{merge_label}, label %{rhs_label}"
            ));
        }
        lines.push(format!("{rhs_label}:"));
        let rhs = self.expression(lines, right, env);
        let rhs_i = rhs.as_int();
        lines.push(format!("store i64 {rhs_i}, ptr %{slot}"));
        lines.push(format!("br label %{merge_label}"));
        lines.push(format!("{merge_label}:"));
        let result = self.temp("logicres");
        lines.push(format!("%{result} = load i64, ptr %{slot}"));
        match (lhs, rhs) {
            (CgValue::Bool(_), CgValue::Bool(_)) => CgValue::Bool(format!("%{result}")),
            (CgValue::Int(_), CgValue::Int(_)) => CgValue::Int(format!("%{result}")),
            _ => panic!("mixed short-circuit operands are not compiled"),
        }
    }

    pub fn conditional(
        &mut self,
        lines: &mut Vec<String>,
        condition: &Expr,
        then_value: &Expr,
        else_value: &Expr,
        env: &mut Env,
    ) -> CgValue {
        let condition = self.expression(lines, condition, env).as_int();
        let test = self.temp("test");
        lines.push(format!("%{test} = icmp ne i64 {condition}, 0"));
        let then_label = self.block("then");
        let else_label = self.block("else");
        let merge_label = self.block("merge");
        let slot = self.temp("cond");
        lines.push(format!("%{slot} = alloca i64"));
        lines.push(format!(
            "br i1 %{test}, label %{then_label}, label %{else_label}"
        ));
        lines.push(format!("{then_label}:"));
        let value = self.expression(lines, then_value, env).as_int();
        lines.push(format!("store i64 {value}, ptr %{slot}"));
        lines.push(format!("br label %{merge_label}"));
        lines.push(format!("{else_label}:"));
        let value = self.expression(lines, else_value, env).as_int();
        lines.push(format!("store i64 {value}, ptr %{slot}"));
        lines.push(format!("br label %{merge_label}"));
        lines.push(format!("{merge_label}:"));
        let result = self.temp("condval");
        lines.push(format!("%{result} = load i64, ptr %{slot}"));
        CgValue::Int(format!("%{result}"))
    }

    /// Formats an f-string with snprintf into a fixed buffer.
    pub fn fstring(
        &mut self,
        lines: &mut Vec<String>,
        parts: &[crate::core::syntax::ast::FStringPart],
        env: &mut Env,
    ) -> CgValue {
        use crate::core::syntax::ast::FStringPart;
        let mut format = String::new();
        let mut arguments = Vec::new();
        for part in parts {
            match part {
                FStringPart::Text(text) => format.push_str(&text.replace('%', "%%")),
                FStringPart::Value {
                    expression,
                    conversion,
                    spec,
                } if conversion.is_none() && spec.is_none() => {
                    match self.expression(lines, expression, env) {
                        CgValue::Str(global) => {
                            format.push_str("%s");
                            let pointer = self.temp("str");
                            let len = self.string_len(&global);
                            lines.push(format!(
                            "%{pointer} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
                        ));
                            arguments.push(format!("ptr %{pointer}"));
                        }
                        CgValue::Int(value) => {
                            format.push_str("%lld");
                            arguments.push(format!("i64 {value}"));
                        }
                        CgValue::Bool(value) => {
                            format.push_str("%s");
                            let pointer = self.bool_text(lines, &value);
                            arguments.push(format!("ptr %{pointer}"));
                        }
                        CgValue::StrPtr(pointer) => {
                            format.push_str("%s");
                            arguments.push(format!("ptr {pointer}"));
                        }
                        CgValue::IntList { .. }
                        | CgValue::ListPtr(_)
                        | CgValue::Dict { .. }
                        | CgValue::Fn { .. }
                        | CgValue::Float(_)
                        | CgValue::Instance { .. } => {
                            panic!("f-string of this value not supported in codegen")
                        }
                    }
                }
                FStringPart::Value { .. } => {
                    panic!("a converted or formatted f-string field is not compiled")
                }
            }
        }
        self.format_buffer(lines, &format, arguments)
    }

    /// Formats a string at run time, sized exactly by a first snprintf.
    pub fn format_buffer(
        &mut self,
        lines: &mut Vec<String>,
        format: &str,
        arguments: Vec<String>,
    ) -> CgValue {
        let global = self.string_global(format);
        let len = self.string_len(&global);
        let fmt = self.temp("fmt");
        lines.push(format!(
            "%{fmt} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
        ));
        let arguments = if arguments.is_empty() {
            String::new()
        } else {
            format!(", {}", arguments.join(", "))
        };
        let size = self.temp("size");
        lines.push(format!(
            "%{size} = call i32 (ptr, i64, ptr, ...) @snprintf(ptr null, i64 0, ptr %{fmt}{arguments})"
        ));
        let signed = self.temp("signed");
        lines.push(format!("%{signed} = sext i32 %{size} to i64"));
        let length = self.temp("length");
        lines.push(format!("%{length} = add i64 %{signed}, 1"));
        let buffer = self.temp("buf");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 %{length})"));
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call i32 (ptr, i64, ptr, ...) @snprintf(ptr %{buffer}, i64 %{length}, ptr %{fmt}{arguments})"
        ));
        CgValue::StrPtr(format!("%{buffer}"))
    }

    pub fn element(
        &mut self,
        lines: &mut Vec<String>,
        nodes: &[crate::core::element::Node],
        env: &mut Env,
    ) -> CgValue {
        let mut format = String::new();
        let mut arguments = Vec::new();
        self.element_nodes(lines, nodes, env, &mut format, &mut arguments);
        self.format_buffer(lines, &format, arguments)
    }

    pub fn element_pointer(
        &mut self,
        lines: &mut Vec<String>,
        nodes: &[crate::core::element::Node],
        env: &mut Env,
    ) -> String {
        match self.element(lines, nodes, env) {
            CgValue::StrPtr(pointer) => pointer,
            _ => unreachable!("format_buffer always returns a string pointer"),
        }
    }

    pub fn element_nodes(
        &mut self,
        lines: &mut Vec<String>,
        nodes: &[crate::core::element::Node],
        env: &mut Env,
        format: &mut String,
        arguments: &mut Vec<String>,
    ) {
        use crate::core::element::{AttributeValue, Node};
        for node in nodes {
            match node {
                Node::Text { value, .. } => format.push_str(&value.replace('%', "%%")),
                Node::Expression { source, .. } => {
                    let expression = crate::core::syntax::parser::parse_expression(source)
                        .expect("template expression");
                    let value = self.expression(lines, &expression, env);
                    self.format_value(lines, value, format, arguments);
                }
                Node::Element {
                    tag,
                    attributes,
                    children,
                    ..
                } => {
                    format.push('<');
                    format.push_str(tag);
                    for attribute in attributes {
                        format.push(' ');
                        format.push_str(&attribute.name);
                        match &attribute.value {
                            None => {}
                            Some(AttributeValue::Text(value)) => {
                                format.push_str("=\"");
                                format.push_str(&value.replace('%', "%%"));
                                format.push('"');
                            }
                            Some(AttributeValue::Expression(source)) => {
                                let expression =
                                    crate::core::syntax::parser::parse_expression(source)
                                        .expect("attribute expression");
                                let value = self.expression(lines, &expression, env);
                                format.push_str("=\"");
                                self.format_value(lines, value, format, arguments);
                                format.push('"');
                            }
                        }
                    }
                    format.push('>');
                    self.element_nodes(lines, children, env, format, arguments);
                    format.push_str(&format!("</{tag}>"));
                }
                Node::Condition {
                    condition,
                    then_body,
                    else_body,
                    ..
                } => {
                    let expression = crate::core::syntax::parser::parse_expression(condition)
                        .expect("template condition");
                    let value = self.expression(lines, &expression, env);
                    let test = self.truth_test(lines, value);
                    let then_pointer = self.element_pointer(lines, then_body, env);
                    let else_pointer = self.element_pointer(lines, else_body, env);
                    let chosen = self.temp("chosen");
                    lines.push(format!(
                        "%{chosen} = select i1 %{test}, ptr {then_pointer}, ptr {else_pointer}"
                    ));
                    format.push_str("%s");
                    arguments.push(format!("ptr %{chosen}"));
                }
                Node::Loop {
                    target,
                    iterable,
                    body,
                    ..
                } => {
                    let expression = crate::core::syntax::parser::parse_expression(iterable)
                        .expect("template loop");
                    let (base, element) = match self.expression(lines, &expression, env) {
                        CgValue::IntList { ptr, element, .. } => (format!("%{ptr}"), element),
                        CgValue::ListPtr(pointer) => (pointer, None),
                        CgValue::Instance { pointer, .. } => (pointer, None),
                        _ => panic!("a native loop needs a list value"),
                    };
                    let length = self.temp("len");
                    lines.push(format!("%{length} = alloca i64"));
                    let limit_value = self.temp("limit_value");
                    lines.push(format!("%{limit_value} = load i64, ptr {base}"));
                    lines.push(format!("store i64 %{limit_value}, ptr %{length}"));
                    let index = self.temp("index");
                    lines.push(format!("%{index} = alloca i64"));
                    lines.push(format!("store i64 0, ptr %{index}"));
                    let accumulator = self.temp("acc");
                    let accumulated = self.temp("acc_len");
                    let initial = self.temp("initial");
                    lines.push(format!("%{accumulator} = alloca ptr"));
                    lines.push(format!("%{accumulated} = alloca i64"));
                    lines.push(format!("%{initial} = call ptr @malloc(i64 1)"));
                    lines.push(format!("store i8 0, ptr %{initial}"));
                    lines.push(format!("store ptr %{initial}, ptr %{accumulator}"));
                    lines.push(format!("store i64 0, ptr %{accumulated}"));
                    let check = self.block("loop");
                    let loop_body = self.block("loop_body");
                    let done = self.block("loop_done");
                    lines.push(format!("br label %{check}"));
                    lines.push(format!("{check}:"));
                    let current = self.temp("i");
                    lines.push(format!("%{current} = load i64, ptr %{index}"));
                    let limit = self.temp("limit");
                    lines.push(format!("%{limit} = load i64, ptr %{length}"));
                    let more = self.temp("more");
                    lines.push(format!("%{more} = icmp slt i64 %{current}, %{limit}"));
                    lines.push(format!("br i1 %{more}, label %{loop_body}, label %{done}"));
                    lines.push(format!("{loop_body}:"));
                    let offset = self.temp("offset");
                    lines.push(format!("%{offset} = add i64 %{current}, 1"));
                    let element_ptr = self.temp("elem");
                    lines.push(format!(
                        "%{element_ptr} = getelementptr inbounds i64, ptr {base}, i64 %{offset}"
                    ));
                    let value = self.temp("val");
                    lines.push(format!("%{value} = load i64, ptr %{element_ptr}"));
                    let mut scope = env.clone();
                    match &element {
                        Some(class) if !target.contains(',') => {
                            let pointer = self.temp("ptr");
                            lines.push(format!("%{pointer} = inttoptr i64 %{value} to ptr"));
                            scope.insert(
                                target.trim().to_string(),
                                CgValue::Instance {
                                    class: class.clone(),
                                    pointer: format!("%{pointer}"),
                                },
                            );
                        }
                        _ => bind_targets(lines, &mut scope, target, &value),
                    }
                    let mut body_format = String::new();
                    let mut body_arguments = Vec::new();
                    self.element_nodes(
                        lines,
                        body,
                        &mut scope,
                        &mut body_format,
                        &mut body_arguments,
                    );
                    let CgValue::StrPtr(part) =
                        self.format_buffer(lines, &body_format, body_arguments)
                    else {
                        unreachable!("format_buffer returns a string pointer")
                    };
                    let part_len = self.temp("part_len");
                    lines.push(format!("%{part_len} = call i64 @strlen(ptr {part})"));
                    let old_len = self.temp("old_len");
                    lines.push(format!("%{old_len} = load i64, ptr %{accumulated}"));
                    let new_len = self.temp("new_len");
                    lines.push(format!("%{new_len} = add i64 %{old_len}, %{part_len}"));
                    let needed = self.temp("needed");
                    lines.push(format!("%{needed} = add i64 %{new_len}, 1"));
                    let current_buffer = self.temp("current");
                    lines.push(format!("%{current_buffer} = load ptr, ptr %{accumulator}"));
                    let grown = self.temp("grown");
                    lines.push(format!(
                        "%{grown} = call ptr @realloc(ptr %{current_buffer}, i64 %{needed})"
                    ));
                    lines.push(format!("store ptr %{grown}, ptr %{accumulator}"));
                    let appended = self.temp("cat");
                    lines.push(format!(
                        "%{appended} = call ptr @strcat(ptr %{grown}, ptr {part})"
                    ));
                    lines.push(format!("store i64 %{new_len}, ptr %{accumulated}"));
                    let next = self.temp("next");
                    lines.push(format!("%{next} = add i64 %{current}, 1"));
                    lines.push(format!("store i64 %{next}, ptr %{index}"));
                    lines.push(format!("br label %{check}"));
                    lines.push(format!("{done}:"));
                    let rendered = self.temp("rendered");
                    lines.push(format!("%{rendered} = load ptr, ptr %{accumulator}"));
                    format.push_str("%s");
                    arguments.push(format!("ptr %{rendered}"));
                }
                Node::Component {
                    name,
                    props,
                    children,
                    ..
                } => {
                    let parameters = self.signatures.get(name).cloned().unwrap_or_default();
                    let mut slots: Vec<Option<CgValue>> = parameters.iter().map(|_| None).collect();
                    for prop in props {
                        let value = match &prop.value {
                            None => CgValue::Int("1".to_string()),
                            Some(AttributeValue::Text(text)) => {
                                CgValue::Str(self.string_global(text))
                            }
                            Some(AttributeValue::Expression(source)) => {
                                let expression =
                                    crate::core::syntax::parser::parse_expression(source)
                                        .expect("prop expression");
                                self.expression(lines, &expression, env)
                            }
                        };
                        match parameters
                            .iter()
                            .position(|parameter| *parameter == prop.name)
                        {
                            Some(index) => slots[index] = Some(value),
                            None => panic!("component {name} has no prop {}", prop.name),
                        }
                    }
                    if !children.is_empty() {
                        let pointer = self.element_pointer(lines, children, env);
                        match parameters
                            .iter()
                            .position(|parameter| parameter == "children")
                        {
                            Some(index) => slots[index] = Some(CgValue::StrPtr(pointer)),
                            None => panic!("component {name} has no children parameter"),
                        }
                    }
                    let values: Vec<CgValue> = slots
                        .into_iter()
                        .map(|slot| slot.unwrap_or(CgValue::Int("0".to_string())))
                        .collect();
                    let call_arguments = self.call_arguments(lines, name, values);
                    let call = self.temp("call");
                    lines.push(format!(
                        "%{call} = call i64 @rune_{}({})",
                        sanitize(name),
                        call_arguments.join(", ")
                    ));
                    if matches!(self.pointer_returns.get(name), Some(PointerReturn::Text)) {
                        let pointer = self.temp("ptr");
                        lines.push(format!("%{pointer} = inttoptr i64 %{call} to ptr"));
                        format.push_str("%s");
                        arguments.push(format!("ptr %{pointer}"));
                    } else {
                        panic!("component {name} does not return an element");
                    }
                }
                _ => panic!("this element node is not compiled"),
            }
        }
    }

    /// Turns an i1 register into the 0 or 1 of a Python bool.
    pub fn bool_value(&mut self, lines: &mut Vec<String>, test: &str) -> CgValue {
        let value = self.temp("bool");
        lines.push(format!("%{value} = zext i1 %{test} to i64"));
        CgValue::Bool(format!("%{value}"))
    }

    /// The pointer to `True` or `False` for a bool register.
    pub fn bool_text(&mut self, lines: &mut Vec<String>, value: &str) -> String {
        let test = self.temp("booltest");
        lines.push(format!("%{test} = icmp ne i64 {value}, 0"));
        let when_true = self.string_pointer(lines, "True");
        let when_false = self.string_pointer(lines, "False");
        let chosen = self.temp("booltext");
        lines.push(format!(
            "%{chosen} = select i1 %{test}, ptr %{when_true}, ptr %{when_false}"
        ));
        chosen
    }

    /// The pointer to a literal string global.
    pub fn string_pointer(&mut self, lines: &mut Vec<String>, value: &str) -> String {
        let global = self.string_global(value);
        let len = self.string_len(&global);
        let pointer = self.temp("str");
        lines.push(format!(
            "%{pointer} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
        ));
        pointer
    }

    /// Tests a value the way Python tests it in a condition.
    pub fn truth_test(&mut self, lines: &mut Vec<String>, value: CgValue) -> String {
        match value {
            CgValue::Int(value) | CgValue::Bool(value) => {
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne i64 {value}, 0"));
                test
            }
            CgValue::Str(global) => {
                let len = self.string_len(&global);
                let pointer = self.temp("str");
                lines.push(format!(
                    "%{pointer} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
                ));
                self.pointer_test(lines, &format!("%{pointer}"))
            }
            CgValue::StrPtr(pointer) => self.pointer_test(lines, &pointer),
            CgValue::IntList { len, .. } => {
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne i64 {len}, 0"));
                test
            }
            CgValue::Dict { len, .. } => {
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne i64 {len}, 0"));
                test
            }
            CgValue::Fn { .. } => {
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne i64 1, 0"));
                test
            }
            CgValue::Float(value) => {
                let test = self.temp("test");
                lines.push(format!("%{test} = fcmp one double %{value}, 0.0"));
                test
            }
            CgValue::ListPtr(pointer) => {
                let length = self.temp("len");
                lines.push(format!("%{length} = load i64, ptr {pointer}"));
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne i64 %{length}, 0"));
                test
            }
            CgValue::Instance { pointer, .. } => {
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne ptr {pointer}, null"));
                test
            }
        }
    }

    pub fn pointer_test(&mut self, lines: &mut Vec<String>, pointer: &str) -> String {
        let length = self.temp("len");
        lines.push(format!("%{length} = call i64 @strlen(ptr {pointer})"));
        let test = self.temp("test");
        lines.push(format!("%{test} = icmp ne i64 %{length}, 0"));
        test
    }

    /// Appends one runtime value to a format string and its arguments.
    pub fn format_value(
        &mut self,
        lines: &mut Vec<String>,
        value: CgValue,
        format: &mut String,
        arguments: &mut Vec<String>,
    ) {
        match value {
            CgValue::Int(value) => {
                format.push_str("%lld");
                arguments.push(format!("i64 {value}"));
            }
            CgValue::Bool(value) => {
                format.push_str("%s");
                let pointer = self.bool_text(lines, &value);
                arguments.push(format!("ptr %{pointer}"));
            }
            CgValue::Str(global) => {
                format.push_str("%s");
                let pointer = self.temp("str");
                let len = self.string_len(&global);
                lines.push(format!(
                    "%{pointer} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
                ));
                arguments.push(format!("ptr %{pointer}"));
            }
            CgValue::StrPtr(pointer) => {
                format.push_str("%s");
                arguments.push(format!("ptr {pointer}"));
            }
            CgValue::IntList { .. }
            | CgValue::ListPtr(_)
            | CgValue::Dict { .. }
            | CgValue::Fn { .. }
            | CgValue::Float(_)
            | CgValue::Instance { .. } => {
                panic!("this value cannot be rendered")
            }
        }
    }

    /// Builds the heap record of a class and fills its fields.
    pub fn constructor(&mut self, class: &Class) -> Vec<String> {
        let info = self.classes.get(&class.name).cloned().unwrap_or_default();
        let init = class
            .methods
            .iter()
            .find(|method| method.name == "__init__");
        let parameters: Vec<String> = init
            .map(|init| {
                init.parameters
                    .iter()
                    .skip(1)
                    .map(|parameter| {
                        let kind = if init.string_parameters.contains(parameter) {
                            "ptr"
                        } else {
                            "i64"
                        };
                        format!("{kind} %{}", sanitize(parameter))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut lines = vec![
            format!(
                "define ptr @rune_{}({}) {{",
                sanitize(&class.name),
                parameters.join(", ")
            ),
            "entry:".to_string(),
        ];
        let object = self.temp("obj");
        lines.push(format!(
            "%{object} = call ptr @malloc(i64 {})",
            info.fields.len().max(1) * 8
        ));
        let mut env = Env::new();
        env.insert(
            "self".to_string(),
            CgValue::Instance {
                class: class.name.clone(),
                pointer: format!("%{object}"),
            },
        );
        if let Some(init) = init {
            for parameter in init.parameters.iter().skip(1) {
                let value = format!("%{}", sanitize(parameter));
                let value = if init.string_parameters.contains(parameter) {
                    CgValue::StrPtr(value)
                } else {
                    CgValue::Int(value)
                };
                env.insert(parameter.clone(), value);
            }
            for statement in &init.body {
                let Stmt::SetAttribute {
                    object: target,
                    name,
                    value,
                } = statement
                else {
                    continue;
                };
                if target != "self" {
                    continue;
                }
                let value = self.expression(&mut lines, value, &mut env);
                let value = self.as_i64(&mut lines, value);
                let Some(index) = info.fields.iter().position(|field| field.name == *name) else {
                    continue;
                };
                let slot = self.temp("field");
                lines.push(format!(
                    "%{slot} = getelementptr inbounds i8, ptr %{object}, i64 {}",
                    index * 8
                ));
                lines.push(format!("store i64 {value}, ptr %{slot}"));
            }
        }
        lines.push(format!("ret ptr %{object}"));
        lines.push("}".to_string());
        lines
    }

    pub fn method_call(
        &mut self,
        lines: &mut Vec<String>,
        object: &Expr,
        name: &str,
        args: &[crate::core::syntax::ast::Argument],
        env: &mut Env,
    ) -> CgValue {
        let object = self.expression(lines, object, env);
        // Built-in string methods on string literals.
        if let CgValue::Str(global) = &object {
            if matches!(name, "upper" | "lower") && args.is_empty() {
                let method_name = format!("str_{name}");
                self.signatures.insert(method_name.clone(), vec![]);
                self.pointer_signatures.insert(method_name.clone(), vec![]);
                self.pointer_returns
                    .insert(method_name.clone(), PointerReturn::Text);
                let call = self.temp("call");
                lines.push(format!(
                    "%{call} = call ptr @rune_{method_name}(ptr @{global})"
                ));
                return CgValue::StrPtr(format!("%{call}"));
            }
            panic!("method call on string literal not supported: {name}");
        }
        let class = match &object {
            CgValue::Instance { class, .. } => class.clone(),
            _ => panic!("method call needs an instance or string literal"),
        };
        let Some(method) = self.methods.get(&(class, name.to_string())).cloned() else {
            panic!("unknown method: {name}");
        };
        let mut values = vec![object];
        for arg in args {
            values.push(self.expression(lines, &arg.value, env));
        }
        let arguments = self.call_arguments(lines, &method, values);
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call i64 @rune_{}({})",
            sanitize(&method),
            arguments.join(", ")
        ));
        match self.pointer_returns.get(&method) {
            Some(PointerReturn::Text) => {
                let pointer = self.temp("ptr");
                lines.push(format!("%{pointer} = inttoptr i64 %{call} to ptr"));
                CgValue::StrPtr(format!("%{pointer}"))
            }
            Some(PointerReturn::List) => {
                let pointer = self.temp("ptr");
                lines.push(format!("%{pointer} = inttoptr i64 %{call} to ptr"));
                CgValue::ListPtr(format!("%{pointer}"))
            }
            None => CgValue::Int(format!("%{call}")),
        }
    }

    pub fn attribute(
        &mut self,
        lines: &mut Vec<String>,
        value: &Expr,
        name: &str,
        env: &mut Env,
    ) -> CgValue {
        let CgValue::Instance { class, pointer } = self.expression(lines, value, env) else {
            panic!("attribute access needs an instance");
        };
        let info = self.classes.get(&class).cloned().unwrap_or_default();
        let Some(index) = info.fields.iter().position(|field| field.name == name) else {
            panic!("unknown field: {name}");
        };
        let slot = self.temp("field");
        lines.push(format!(
            "%{slot} = getelementptr inbounds i8, ptr {pointer}, i64 {}",
            index * 8
        ));
        let loaded = self.temp("loaded");
        lines.push(format!("%{loaded} = load i64, ptr %{slot}"));
        if let Some(class) = info.fields[index]
            .instance
            .clone()
            .filter(|class| self.classes.contains_key(class))
        {
            let pointer = self.temp("ptr");
            lines.push(format!("%{pointer} = inttoptr i64 %{loaded} to ptr"));
            CgValue::Instance {
                class,
                pointer: format!("%{pointer}"),
            }
        } else if info.fields[index].is_string {
            let pointer = self.temp("ptr");
            lines.push(format!("%{pointer} = inttoptr i64 %{loaded} to ptr"));
            CgValue::StrPtr(format!("%{pointer}"))
        } else {
            CgValue::Int(format!("%{loaded}"))
        }
    }

    /// Stores an integer value into an instance field. String and instance
    /// fields decline to the interpreter through `try_emit_ir`.
    pub fn set_attribute(
        &mut self,
        lines: &mut Vec<String>,
        object: &str,
        name: &str,
        value: CgValue,
        env: &mut Env,
    ) {
        let CgValue::Instance { class, pointer } = env
            .get(object)
            .cloned()
            .unwrap_or_else(|| panic!("unknown instance in codegen: {object}"))
        else {
            panic!("attribute assignment needs an instance");
        };
        let info = self.classes.get(&class).cloned().unwrap_or_default();
        let Some(index) = info.fields.iter().position(|field| field.name == name) else {
            panic!("unknown field: {name}");
        };
        if info.fields[index].is_string || info.fields[index].instance.is_some() {
            panic!("only integer fields are compiled");
        }
        let value = value.as_int();
        let slot = self.temp("field");
        lines.push(format!(
            "%{slot} = getelementptr inbounds i8, ptr {pointer}, i64 {}",
            index * 8
        ));
        lines.push(format!("store i64 {value}, ptr %{slot}"));
    }

    /// Emits an overflow-checked i64 operation and returns its value. The
    /// overflow branch jumps to the function's shared `overflow` block.
    pub fn checked_int(
        &mut self,
        lines: &mut Vec<String>,
        kind: &str,
        left: &str,
        right: &str,
        temp: &str,
    ) {
        lines.push(format!(
            "%{temp}.pair = call {{ i64, i1 }} @llvm.s{kind}.with.overflow.i64(i64 {left}, i64 {right})"
        ));
        lines.push(format!(
            "%{temp} = extractvalue {{ i64, i1 }} %{temp}.pair, 0"
        ));
        lines.push(format!(
            "%{temp}.overflow = extractvalue {{ i64, i1 }} %{temp}.pair, 1"
        ));
        let ok = self.block("op.ok");
        lines.push(format!(
            "br i1 %{temp}.overflow, label %overflow, label %{ok}"
        ));
        lines.push(format!("{ok}:"));
        self.overflow_used = true;
    }

    /// Emits an integer arithmetic operation on already-materialized i64
    /// values and returns its value. Shared by binary expressions and the
    /// augmented assignment forms so the operation set stays in one place.
    pub fn arith(
        &mut self,
        lines: &mut Vec<String>,
        op: BinaryOp,
        left: &str,
        right: &str,
        temp: &str,
    ) -> CgValue {
        match op {
            BinaryOp::Add => self.checked_int(lines, "add", left, right, temp),
            BinaryOp::Sub => self.checked_int(lines, "sub", left, right, temp),
            BinaryOp::Mul => self.checked_int(lines, "mul", left, right, temp),
            BinaryOp::Div => lines.push(format!("%{temp} = sdiv i64 {left}, {right}")),
            BinaryOp::Mod => {
                // Python modulo: le résultat a le signe du diviseur.
                // r = srem(a, b); si r != 0 et les signes diffèrent, r += b.
                let r = self.temp("mod_r");
                lines.push(format!("%{r} = srem i64 {left}, {right}"));
                let r_nonzero = self.temp("mod_rnz");
                lines.push(format!("%{r_nonzero} = icmp ne i64 %{r}, 0"));
                let left_neg = self.temp("mod_ln");
                let right_neg = self.temp("mod_rn");
                lines.push(format!("%{left_neg} = icmp slt i64 {left}, 0"));
                lines.push(format!("%{right_neg} = icmp slt i64 {right}, 0"));
                let signs_differ = self.temp("mod_sd");
                lines.push(format!(
                    "%{signs_differ} = xor i1 %{left_neg}, %{right_neg}"
                ));
                let adjust = self.temp("mod_adj");
                lines.push(format!("%{adjust} = and i1 %{r_nonzero}, %{signs_differ}"));
                let r_plus_b = self.temp("mod_rpb");
                lines.push(format!("%{r_plus_b} = add i64 %{r}, {right}"));
                let result = self.temp("mod_result");
                lines.push(format!(
                    "%{result} = select i1 %{adjust}, i64 %{r_plus_b}, i64 %{r}"
                ));
                return CgValue::Int(format!("%{result}"));
            }
            _ => panic!("this operator is not compiled"),
        }
        CgValue::Int(format!("%{temp}"))
    }

    pub fn string_global(&mut self, value: &str) -> String {
        let name = format!("rune_str_{}", self.next);
        self.next += 1;
        let bytes = value.as_bytes();
        let mut encoded = String::new();
        for b in bytes {
            encoded.push_str(&format!("\\{:02X}", b));
        }
        encoded.push_str("\\00");
        let len = bytes.len() + 1;
        self.str_globals.push(format!(
            "@{name} = private constant [{len} x i8] c\"{encoded}\""
        ));
        name
    }
}
