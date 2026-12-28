use super::*;

impl Generator {
    pub(super) fn constructor(&mut self, class: &Class) -> Vec<String> {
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

    pub(super) fn method_call(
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

    pub(super) fn attribute(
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
    pub(super) fn set_attribute(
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
    pub(super) fn checked_int(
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
    pub(super) fn arith(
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
}
