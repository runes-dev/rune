use super::*;

impl Generator {
    pub(super) fn binary(
        &mut self,
        lines: &mut Vec<String>,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        env: &mut Env,
    ) -> CgValue {
        match op {
            BinaryOp::In => {
                let contains = self.set_contains(lines, right, left, env);
                let contains_i = self.as_i64(lines, contains);
                let test = self.temp("in_test");
                lines.push(format!("%{test} = icmp ne i64 %{contains_i}, 0"));
                return self.bool_value(lines, &test);
            }
            BinaryOp::NotIn => {
                let contains = self.set_contains(lines, right, left, env);
                let contains_i = self.as_i64(lines, contains);
                let test = self.temp("notin_test");
                lines.push(format!("%{test} = icmp eq i64 %{contains_i}, 0"));
                return self.bool_value(lines, &test);
            }
            _ => {}
        }
        let left_val = self.expression(lines, left, env);
        let right_val = self.expression(lines, right, env);
        let is_float =
            matches!(left_val, CgValue::Float(_)) || matches!(right_val, CgValue::Float(_));
        let temp = self.temp("op");
        match op {
            BinaryOp::In | BinaryOp::NotIn => unreachable!("handled above"),
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                if is_float {
                    let left_f = match left_val {
                        CgValue::Float(v) => v,
                        CgValue::Int(v) | CgValue::Bool(v) => {
                            let tmp = self.temp("float_conv");
                            lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                            format!("%{tmp}")
                        }
                        _ => panic!("float operation with non-numeric operand"),
                    };
                    let right_f = match right_val {
                        CgValue::Float(v) => v,
                        CgValue::Int(v) | CgValue::Bool(v) => {
                            let tmp = self.temp("float_conv");
                            lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                            format!("%{tmp}")
                        }
                        _ => panic!("float operation with non-numeric operand"),
                    };
                    let result = match op {
                        BinaryOp::Add => {
                            let r = self.temp("fadd");
                            lines.push(format!("%{} = fadd double {}, {}", r, left_f, right_f));
                            r
                        }
                        BinaryOp::Sub => {
                            let r = self.temp("fsub");
                            lines.push(format!("%{} = fsub double {}, {}", r, left_f, right_f));
                            r
                        }
                        BinaryOp::Mul => {
                            let r = self.temp("fmul");
                            lines.push(format!("%{} = fmul double {}, {}", r, left_f, right_f));
                            r
                        }
                        _ => unreachable!(),
                    };
                    return CgValue::Float(result);
                }
                let left_i = left_val.as_int();
                let right_i = right_val.as_int();
                return self.arith(lines, op, &left_i, &right_i, &temp);
            }
            BinaryOp::Div => {
                // Division vraie: produit toujours un float. Les opérands
                // entiers sont convertis en double avant la division
                // (semantics Python 3: 7 / 2 == 3.5).
                let left_f = match left_val {
                    CgValue::Float(v) => v,
                    CgValue::Int(v) | CgValue::Bool(v) => {
                        let tmp = self.temp("float_conv");
                        lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                        format!("%{tmp}")
                    }
                    _ => panic!("float operation with non-numeric operand"),
                };
                let right_f = match right_val {
                    CgValue::Float(v) => v,
                    CgValue::Int(v) | CgValue::Bool(v) => {
                        let tmp = self.temp("float_conv");
                        lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                        format!("%{tmp}")
                    }
                    _ => panic!("float operation with non-numeric operand"),
                };
                let r = self.temp("fdiv");
                lines.push(format!("%{} = fdiv double {}, {}", r, left_f, right_f));
                return CgValue::Float(r);
            }
            BinaryOp::Mod => {
                let left_i = left_val.as_int();
                let right_i = right_val.as_int();
                return self.arith(lines, op, &left_i, &right_i, &temp);
            }
            BinaryOp::Lt
            | BinaryOp::Gt
            | BinaryOp::Le
            | BinaryOp::Ge
            | BinaryOp::Eq
            | BinaryOp::Ne => {
                if is_float {
                    let left_f = match left_val {
                        CgValue::Float(v) => v,
                        CgValue::Int(v) | CgValue::Bool(v) => {
                            let tmp = self.temp("float_conv");
                            lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                            tmp
                        }
                        _ => panic!("float comparison with non-numeric operand"),
                    };
                    let right_f = match right_val {
                        CgValue::Float(v) => v,
                        CgValue::Int(v) | CgValue::Bool(v) => {
                            let tmp = self.temp("float_conv");
                            lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                            tmp
                        }
                        _ => panic!("float comparison with non-numeric operand"),
                    };
                    let (opcode, result) = match op {
                        BinaryOp::Lt => ("olt", self.temp("fcmp_lt")),
                        BinaryOp::Gt => ("ogt", self.temp("fcmp_gt")),
                        BinaryOp::Le => ("ole", self.temp("fcmp_le")),
                        BinaryOp::Ge => ("oge", self.temp("fcmp_ge")),
                        BinaryOp::Eq => ("oeq", self.temp("fcmp_eq")),
                        BinaryOp::Ne => ("one", self.temp("fcmp_ne")),
                        _ => unreachable!(),
                    };
                    lines.push(format!(
                        "%{} = fcmp {} double {}, {}",
                        result, opcode, left_f, right_f
                    ));
                    return self.bool_value(lines, &result);
                }
                let left_i = left_val.as_int();
                let right_i = right_val.as_int();
                let result = match op {
                    BinaryOp::Lt => {
                        let r = self.temp("icmp_lt");
                        lines.push(format!("%{} = icmp slt i64 {}, {}", r, left_i, right_i));
                        r
                    }
                    BinaryOp::Gt => {
                        let r = self.temp("icmp_gt");
                        lines.push(format!("%{} = icmp sgt i64 {}, {}", r, left_i, right_i));
                        r
                    }
                    BinaryOp::Le => {
                        let r = self.temp("icmp_le");
                        lines.push(format!("%{} = icmp sle i64 {}, {}", r, left_i, right_i));
                        r
                    }
                    BinaryOp::Ge => {
                        let r = self.temp("icmp_ge");
                        lines.push(format!("%{} = icmp sge i64 {}, {}", r, left_i, right_i));
                        r
                    }
                    BinaryOp::Eq => {
                        let r = self.temp("icmp_eq");
                        lines.push(format!("%{} = icmp eq i64 {}, {}", r, left_i, right_i));
                        r
                    }
                    BinaryOp::Ne => {
                        let r = self.temp("icmp_ne");
                        lines.push(format!("%{} = icmp ne i64 {}, {}", r, left_i, right_i));
                        r
                    }
                    _ => unreachable!(),
                };
                return self.bool_value(lines, &result);
            }
            BinaryOp::FloorDiv => {
                let left_i = left_val.as_int();
                let right_i = right_val.as_int();
                // Division entière façon Python (floor): si le reste est non
                // nul et les signes diffèrent, on soustrait 1 au quotient
                // truncatif du C.
                let q = self.temp("fdiv_q");
                lines.push(format!("%{q} = sdiv i64 {left_i}, {right_i}"));
                let r = self.temp("fdiv_r");
                lines.push(format!("%{r} = srem i64 {left_i}, {right_i}"));
                let r_nonzero = self.temp("fdiv_rnz");
                lines.push(format!("%{r_nonzero} = icmp ne i64 %{r}, 0"));
                let left_neg = self.temp("fdiv_ln");
                let right_neg = self.temp("fdiv_rn");
                lines.push(format!("%{left_neg} = icmp slt i64 {left_i}, 0"));
                lines.push(format!("%{right_neg} = icmp slt i64 {right_i}, 0"));
                let signs_differ = self.temp("fdiv_sd");
                lines.push(format!(
                    "%{signs_differ} = xor i1 %{left_neg}, %{right_neg}"
                ));
                let adjust = self.temp("fdiv_adj");
                lines.push(format!("%{adjust} = and i1 %{r_nonzero}, %{signs_differ}"));
                let q_minus_one = self.temp("fdiv_qm1");
                lines.push(format!("%{q_minus_one} = sub i64 %{q}, 1"));
                lines.push(format!(
                    "%{temp} = select i1 %{adjust}, i64 %{q_minus_one}, i64 %{q}"
                ));
                return CgValue::Int(format!("%{temp}"));
            }
            BinaryOp::Pow => {
                let left_i = left_val.as_int();
                let right_i = right_val.as_int();
                // Puissance entière à exposant non négatif par boucle.
                let result_reg = self.temp("pow_result");
                lines.push(format!("%{result_reg} = alloca i64"));
                lines.push(format!("store i64 1, ptr %{result_reg}"));
                let i_reg = self.temp("pow_i");
                lines.push(format!("%{i_reg} = alloca i64"));
                lines.push(format!("store i64 0, ptr %{i_reg}"));
                let check = self.block("pow_check");
                let body = self.block("pow_body");
                let done = self.block("pow_done");
                lines.push(format!("br label %{check}"));
                lines.push(format!("{check}:"));
                let i_val = self.temp("pow_i_val");
                lines.push(format!("%{i_val} = load i64, ptr %{i_reg}"));
                let cond = self.temp("pow_cond");
                lines.push(format!("%{cond} = icmp slt i64 %{i_val}, {right_i}"));
                lines.push(format!("br i1 %{cond}, label %{body}, label %{done}"));
                lines.push(format!("{body}:"));
                let cur = self.temp("pow_cur");
                lines.push(format!("%{cur} = load i64, ptr %{result_reg}"));
                let multiplied = self.temp("pow_mul");
                lines.push(format!("%{multiplied} = mul i64 %{cur}, {left_i}"));
                lines.push(format!("store i64 %{multiplied}, ptr %{result_reg}"));
                let next_i = self.temp("pow_next_i");
                lines.push(format!("%{next_i} = add i64 %{i_val}, 1"));
                lines.push(format!("store i64 %{next_i}, ptr %{i_reg}"));
                lines.push(format!("br label %{check}"));
                lines.push(format!("{done}:"));
                lines.push(format!("%{temp} = load i64, ptr %{result_reg}"));
                return CgValue::Int(format!("%{temp}"));
            }
        }
    }

    pub(super) fn call(
        &mut self,
        lines: &mut Vec<String>,
        name: &str,
        args: &[crate::core::syntax::ast::Argument],
        env: &mut Env,
    ) -> CgValue {
        let mut evaluated = Vec::with_capacity(args.len());
        for arg in args {
            evaluated.push((arg.name.clone(), self.expression(lines, &arg.value, env)));
        }
        // `open(path)` returns a file object (`rune_file` instance).
        if name == "open" {
            let Some((_, path_value)) = evaluated.first() else {
                panic!("open() takes exactly one argument");
            };
            let path_ptr = self.as_ptr(lines, path_value.clone());
            let call = self.temp("call");
            lines.push(format!(
                "%{call} = call ptr @rune_file_open(ptr {path_ptr})"
            ));
            return CgValue::Instance {
                class: "rune_file".to_string(),
                pointer: format!("%{call}"),
            };
        }
        // Resolve a lambda stored in a variable to its synthetic function name.
        let resolved_name = if let Some(CgValue::Fn { name: fn_name, .. }) = env.get(name) {
            fn_name.as_str()
        } else {
            name
        };
        if resolved_name == "print" {
            // Python's print separates arguments with a space and ends with a
            // newline. Print each value without a trailing newline, prefixing
            // every value after the first with a space, then print a final
            // newline.
            let newline_str = self.string_global("\n");
            let space_str = self.string_global(" ");
            for (index, (_, value)) in evaluated.iter().enumerate() {
                if index > 0 {
                    let space_ptr = self.temp("space_ptr");
                    let space_len = self.string_len(&space_str);
                    lines.push(format!(
                        "%{space_ptr} = getelementptr inbounds [{space_len} x i8], ptr @{space_str}, i64 0, i64 0"
                    ));
                    let temp = self.temp("call");
                    lines.push(format!(
                        "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{space_ptr})"
                    ));
                }
                match value {
                    CgValue::Str(global) => {
                        let ptr = self.temp("str");
                        let len = self.string_len(global);
                        lines.push(format!(
                            "%{ptr} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
                        ));
                        let temp = self.temp("call");
                        lines.push(format!(
                            "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{ptr})"
                        ));
                    }
                    CgValue::Int(int_value) => {
                        let temp = self.temp("call");
                        lines.push(format!(
                            "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_fmt_raw, i64 {int_value})"
                        ));
                    }
                    CgValue::Bool(bool_value) => {
                        let pointer = self.bool_text(lines, bool_value);
                        let temp = self.temp("call");
                        lines.push(format!(
                            "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{pointer})"
                        ));
                    }
                    CgValue::StrPtr(pointer) => {
                        let temp = self.temp("call");
                        lines.push(format!(
                            "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr {pointer})"
                        ));
                    }
                    CgValue::Float(value) => {
                        let buf = self.temp("float_buf");
                        lines.push(format!("%{} = alloca i64, i64 16", buf));
                        let fmt = self.temp("float_fmt");
                        lines.push(format!(
                            "%{} = getelementptr inbounds [4 x i8], ptr @rune_fmt_f, i64 0, i64 0",
                            fmt
                        ));
                        let temp = self.temp("float_call");
                        let operand = self.float_operand(value);
                        lines.push(format!(
                            "%{} = call i32 (i8*, i64, i8*, ...) @snprintf(i8* %{}, i64 128, i8* %{}, double {})",
                            temp, buf, fmt, operand
                        ));
                        let ptr = self.temp("float_ptr");
                        lines.push(format!(
                            "%{} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{})",
                            ptr, buf
                        ));
                    }
                    CgValue::IntList { .. }
                    | CgValue::ListPtr(_)
                    | CgValue::Dict { .. }
                    | CgValue::Fn { .. }
                    | CgValue::Instance { .. } => {
                        panic!("print of this value not supported in codegen")
                    }
                }
            }
            let newline_ptr = self.temp("newline_ptr");
            let newline_len = self.string_len(&newline_str);
            lines.push(format!(
                "%{newline_ptr} = getelementptr inbounds [{newline_len} x i8], ptr @{newline_str}, i64 0, i64 0"
            ));
            let temp = self.temp("call");
            lines.push(format!(
                "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{newline_ptr})"
            ));
            return CgValue::Int("0".to_string());
        }
        if resolved_name == "sum" {
            let [(_, value)] = evaluated.as_slice() else {
                panic!("sum expects one argument in codegen");
            };
            let base = match value {
                CgValue::IntList { ptr, .. } => format!("%{ptr}"),
                CgValue::ListPtr(pointer) => pointer.clone(),
                _ => panic!("sum expects an int list in codegen"),
            };
            let total = self.temp("sum");
            lines.push(format!("%{total} = alloca i64"));
            lines.push(format!("store i64 0, ptr %{total}"));
            let index = self.temp("sum_index");
            lines.push(format!("%{index} = alloca i64"));
            lines.push(format!("store i64 0, ptr %{index}"));
            let check = self.block("sum");
            let body = self.block("sum_body");
            let done = self.block("sum_done");
            lines.push(format!("br label %{check}"));
            lines.push(format!("{check}:"));
            let current = self.temp("sum_i");
            lines.push(format!("%{current} = load i64, ptr %{index}"));
            let length = self.temp("sum_len");
            lines.push(format!("%{length} = load i64, ptr {base}"));
            let more = self.temp("sum_more");
            lines.push(format!("%{more} = icmp slt i64 %{current}, %{length}"));
            lines.push(format!("br i1 %{more}, label %{body}, label %{done}"));
            lines.push(format!("{body}:"));
            let offset = self.temp("sum_offset");
            lines.push(format!("%{offset} = add i64 %{current}, 1"));
            let element = self.temp("sum_elem");
            lines.push(format!(
                "%{element} = getelementptr inbounds i64, ptr {base}, i64 %{offset}"
            ));
            let value = self.temp("sum_val");
            lines.push(format!("%{value} = load i64, ptr %{element}"));
            let current_total = self.temp("sum_cur");
            lines.push(format!("%{current_total} = load i64, ptr %{total}"));
            let added = self.temp("sum_add");
            lines.push(format!("%{added} = add i64 %{current_total}, %{value}"));
            lines.push(format!("store i64 %{added}, ptr %{total}"));
            let next = self.temp("sum_next");
            lines.push(format!("%{next} = add i64 %{current}, 1"));
            lines.push(format!("store i64 %{next}, ptr %{index}"));
            lines.push(format!("br label %{check}"));
            lines.push(format!("{done}:"));
            let result = self.temp("sum_result");
            lines.push(format!("%{result} = load i64, ptr %{total}"));
            return CgValue::Int(format!("%{result}"));
        }
        let values = self.ordered_arguments(resolved_name, evaluated);
        let arguments = self.call_arguments(lines, resolved_name, values);
        if self.classes.contains_key(name) {
            let object = self.temp("object");
            lines.push(format!(
                "%{object} = call ptr @rune_{}({})",
                sanitize(name),
                arguments.join(", ")
            ));
            return CgValue::Instance {
                class: name.to_string(),
                pointer: format!("%{object}"),
            };
        }
        let temp = self.temp("call");
        lines.push(format!(
            "%{temp} = call i64 @rune_{}({})",
            sanitize(resolved_name),
            arguments.join(", ")
        ));
        match self.pointer_returns.get(name) {
            Some(PointerReturn::Text) => {
                let pointer = self.temp("ptr");
                lines.push(format!("%{pointer} = inttoptr i64 %{temp} to ptr"));
                CgValue::StrPtr(format!("%{pointer}"))
            }
            Some(PointerReturn::List) => {
                let pointer = self.temp("ptr");
                lines.push(format!("%{pointer} = inttoptr i64 %{temp} to ptr"));
                CgValue::ListPtr(format!("%{pointer}"))
            }
            None => CgValue::Int(format!("%{temp}")),
        }
    }

    /// One i64 representation for the return slot.
    /// Arguments in parameter order, with pointers for `str` parameters.
    pub(super) fn call_arguments(
        &mut self,
        lines: &mut Vec<String>,
        name: &str,
        values: Vec<CgValue>,
    ) -> Vec<String> {
        let parameters = self.signatures.get(name).cloned().unwrap_or_default();
        let pointer_parameters = self
            .pointer_signatures
            .get(name)
            .cloned()
            .unwrap_or_default();
        let mut arguments = Vec::with_capacity(values.len());
        for (index, value) in values.into_iter().enumerate() {
            let is_pointer = parameters
                .get(index)
                .is_some_and(|parameter| pointer_parameters.contains(parameter));
            if is_pointer {
                let pointer = self.as_ptr(lines, value);
                arguments.push(format!("ptr {pointer}"));
            } else {
                let value = self.as_i64(lines, value);
                arguments.push(format!("i64 {value}"));
            }
        }
        arguments
    }

    pub(super) fn as_ptr(&mut self, lines: &mut Vec<String>, value: CgValue) -> String {
        match value {
            CgValue::Str(global) => {
                let len = self.string_len(&global);
                let pointer = self.temp("str");
                lines.push(format!(
                    "%{pointer} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
                ));
                format!("%{pointer}")
            }
            CgValue::StrPtr(pointer) => pointer,
            CgValue::IntList { ptr, .. } => format!("%{ptr}"),
            CgValue::ListPtr(pointer) => pointer,
            CgValue::Dict { .. } | CgValue::Fn { .. } | CgValue::Float(_) => {
                panic!("dict, function or float cannot be converted to pointer")
            }
            CgValue::Int(value) | CgValue::Bool(value) => {
                let pointer = self.temp("ptr");
                lines.push(format!("%{pointer} = inttoptr i64 {value} to ptr"));
                format!("%{pointer}")
            }
            CgValue::Instance { pointer, .. } => pointer,
        }
    }

    /// Formate une valeur `CgValue::Float` comme opérande LLVM `double`.
    /// Les constantes littérales (ex. `3.5`, `-2`) sont retournées telles
    /// quelles ; les registres (ex. `fadd2`) reçoivent un préfixe `%`.
    pub(super) fn float_operand(&self, value: &str) -> String {
        match value.chars().next() {
            Some(c) if c.is_ascii_digit() || c == '.' || c == '-' => value.to_string(),
            _ => format!("%{value}"),
        }
    }

    pub(super) fn as_i64(&mut self, lines: &mut Vec<String>, value: CgValue) -> String {
        match value {
            CgValue::Int(value) | CgValue::Bool(value) => value,
            CgValue::Str(global) => {
                let len = self.string_len(&global);
                let pointer = self.temp("str");
                lines.push(format!(
                    "%{pointer} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
                ));
                let integer = self.temp("int");
                lines.push(format!("%{integer} = ptrtoint ptr %{pointer} to i64"));
                format!("%{integer}")
            }
            CgValue::StrPtr(pointer) => {
                let integer = self.temp("int");
                lines.push(format!("%{integer} = ptrtoint ptr {pointer} to i64"));
                format!("%{integer}")
            }
            CgValue::IntList { ptr, .. } => {
                let integer = self.temp("int");
                lines.push(format!("%{integer} = ptrtoint ptr %{ptr} to i64"));
                format!("%{integer}")
            }
            CgValue::Dict { .. } | CgValue::Fn { .. } | CgValue::Float(_) => {
                panic!("dict, function or float cannot be converted to i64")
            }
            CgValue::ListPtr(pointer) => {
                let integer = self.temp("int");
                lines.push(format!("%{integer} = ptrtoint ptr {pointer} to i64"));
                format!("%{integer}")
            }
            CgValue::Instance { pointer, .. } => {
                let integer = self.temp("int");
                lines.push(format!("%{integer} = ptrtoint ptr {pointer} to i64"));
                format!("%{integer}")
            }
        }
    }

    /// Places keyword arguments in parameter order when the signature is known.
    pub(super) fn ordered_arguments(
        &self,
        name: &str,
        evaluated: Vec<(Option<String>, CgValue)>,
    ) -> Vec<CgValue> {
        let Some(parameters) = self.signatures.get(name) else {
            return evaluated.into_iter().map(|(_, value)| value).collect();
        };
        if evaluated.iter().all(|(name, _)| name.is_none()) {
            return evaluated.into_iter().map(|(_, value)| value).collect();
        }
        let mut slots: Vec<Option<CgValue>> = parameters.iter().map(|_| None).collect();
        let mut position = 0;
        for (keyword, value) in evaluated {
            match keyword {
                None => {
                    if position < slots.len() {
                        slots[position] = Some(value);
                    }
                    position += 1;
                }
                Some(keyword) => {
                    let index = parameters
                        .iter()
                        .position(|parameter| *parameter == keyword)
                        .unwrap_or_else(|| panic!("unknown keyword argument: {keyword}"));
                    slots[index] = Some(value);
                }
            }
        }
        slots
            .into_iter()
            .map(|slot| slot.unwrap_or(CgValue::Int("0".to_string())))
            .collect()
    }

    pub(super) fn string_len(&self, global: &str) -> usize {
        for line in &self.str_globals {
            if line.starts_with(&format!("@{global} = private constant [")) {
                if let Some(start) = line.find('[') {
                    if let Some(end) = line[start..].find(" x i8]") {
                        if let Ok(len) = line[start + 1..start + end].parse::<usize>() {
                            return len;
                        }
                    }
                }
            }
        }
        panic!("unknown string global: {global}")
    }

    pub(super) fn temp(&mut self, prefix: &str) -> String {
        let value = self.next;
        self.next += 1;
        format!("{prefix}{value}")
    }

    pub(super) fn block(&mut self, prefix: &str) -> String {
        self.temp(prefix)
    }
}
