use super::*;

impl Generator {
    pub(super) fn string_global(&mut self, value: &str) -> String {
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

    pub(super) fn list(&mut self, lines: &mut Vec<String>, items: &[Expr], env: &mut Env) -> CgValue {
        let len = items.len();
        let width = len + 1;
        let ptr = self.temp("list");
        lines.push(format!("%{ptr} = call ptr @malloc(i64 {})", width * 8));
        let header = self.temp("header");
        lines.push(format!(
            "%{header} = getelementptr inbounds [{width} x i64], ptr %{ptr}, i64 0, i64 0"
        ));
        lines.push(format!("store i64 {len}, ptr %{header}"));
        let mut element = None;
        let mut bools = true;
        for (index, item) in items.iter().enumerate() {
            let value = self.expression(lines, item, env);
            if let CgValue::Instance { class, .. } = &value {
                element = Some(class.clone());
            }
            if !matches!(value, CgValue::Bool(_)) {
                bools = false;
            }
            let value = self.as_i64(lines, value);
            let slot = self.temp("slot");
            lines.push(format!(
                "%{slot} = getelementptr inbounds [{width} x i64], ptr %{ptr}, i64 0, i64 {}",
                index + 1
            ));
            lines.push(format!("store i64 {value}, ptr %{slot}"));
        }
        CgValue::IntList {
            ptr,
            len,
            element,
            bools,
        }
    }

    /// Builds a dict record: header = entry count, then key1, value1, key2,
    /// value2, ... Keys and values must be ints.
    pub(super) fn dict(
        &mut self,
        lines: &mut Vec<String>,
        entries: &[(Expr, Expr)],
        env: &mut Env,
    ) -> CgValue {
        let len = entries.len();
        let width = 1 + 2 * len;
        let ptr = self.temp("dict");
        lines.push(format!("%{ptr} = call ptr @malloc(i64 {})", width * 8));
        let header = self.temp("header");
        lines.push(format!(
            "%{header} = getelementptr inbounds [{width} x i64], ptr %{ptr}, i64 0, i64 0"
        ));
        lines.push(format!("store i64 {len}, ptr %{header}"));
        for (index, (key, value)) in entries.iter().enumerate() {
            let key_val = self.expression(lines, key, env).as_int();
            let key_slot = self.temp("dict_key");
            lines.push(format!(
                "%{key_slot} = getelementptr inbounds [{width} x i64], ptr %{ptr}, i64 0, i64 {}",
                1 + 2 * index
            ));
            lines.push(format!("store i64 {key_val}, ptr %{key_slot}"));
            let value_val = self.expression(lines, value, env).as_int();
            let value_slot = self.temp("dict_val");
            lines.push(format!(
                "%{value_slot} = getelementptr inbounds [{width} x i64], ptr %{ptr}, i64 0, i64 {}",
                2 + 2 * index
            ));
            lines.push(format!("store i64 {value_val}, ptr %{value_slot}"));
        }
        CgValue::Dict { ptr, len }
    }

    /// Looks up `key` in a dict and returns the value slot pointer.
    /// Linear search; KeyError (exit 1) if the key is absent.
    pub(super) fn dict_get(
        &mut self,
        lines: &mut Vec<String>,
        container: &Expr,
        key: &Expr,
        env: &mut Env,
    ) -> CgValue {
        let CgValue::Dict { ptr, len } = self.expression(lines, container, env) else {
            panic!("subscript needs a dict in codegen");
        };
        let key = self.expression(lines, key, env);
        let key_val = self.as_i64(lines, key);

        let count = self.temp("dict_count");
        lines.push(format!("%{count} = load i64, ptr %{ptr}"));
        let i_reg = self.temp("dict_i");
        lines.push(format!("%{i_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{i_reg}"));
        let check = self.block("dict_check");
        let body = self.block("dict_body");
        let done = self.block("dict_done");
        let found = self.block("dict_found");
        let next = self.block("dict_next");
        let not_found = self.block("dict_not_found");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let i = self.temp("dict_i_load");
        lines.push(format!("%{i} = load i64, ptr %{i_reg}"));
        let cond = self.temp("dict_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{i}, %{count}"));
        lines.push(format!("br i1 %{cond}, label %{body}, label %{not_found}"));
        lines.push(format!("{body}:"));
        let key_idx = self.temp("dict_key_idx");
        lines.push(format!("%{key_idx} = mul i64 %{i}, 2"));
        let key_ptr = self.temp("dict_key_ptr");
        lines.push(format!("%{key_ptr} = add i64 %{key_idx}, 1"));
        let key_gep = self.temp("dict_key_gep");
        lines.push(format!(
            "%{key_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{key_ptr}"
        ));
        let stored_key = self.temp("dict_stored_key");
        lines.push(format!("%{stored_key} = load i64, ptr %{key_gep}"));
        let eq = self.temp("dict_eq");
        lines.push(format!("%{eq} = icmp eq i64 %{stored_key}, {key_val}"));
        lines.push(format!("br i1 %{eq}, label %{found}, label %{next}"));
        lines.push(format!("{next}:"));
        let next_i = self.temp("dict_next_i");
        lines.push(format!("%{next_i} = add i64 %{i}, 1"));
        lines.push(format!("store i64 %{next_i}, ptr %{i_reg}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{found}:"));
        let val_idx = self.temp("dict_val_idx");
        lines.push(format!("%{val_idx} = mul i64 %{i}, 2"));
        let val_ptr = self.temp("dict_val_ptr");
        lines.push(format!("%{val_ptr} = add i64 %{val_idx}, 2"));
        let val_gep = self.temp("dict_val_gep");
        lines.push(format!(
            "%{val_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{val_ptr}"
        ));
        let loaded = self.temp("dict_loaded");
        lines.push(format!("%{loaded} = load i64, ptr %{val_gep}"));
        lines.push(format!("br label %{done}"));
        lines.push(format!("{not_found}:"));
        lines.push(format!("call i32 @exit(i32 1)"));
        lines.push(format!("unreachable"));
        lines.push(format!("{done}:"));
        CgValue::Int(format!("%{loaded}"))
    }

    /// Builds a list from `[element for target in iterable [if condition]]`.
    /// Only int elements and a single `for` clause are supported. The result
    /// is allocated with the source length as an upper bound and the real
    /// count is stored in the header at the end.
    pub(super) fn list_comp(
        &mut self,
        lines: &mut Vec<String>,
        element: &Expr,
        target: &str,
        iterable: &Expr,
        condition: &Option<Expr>,
        is_set: bool,
        env: &mut Env,
    ) -> CgValue {
        let source = self.expression(lines, iterable, env);
        let (base, len) = match source {
            CgValue::IntList { ptr, len, .. } => (format!("%{ptr}"), len.to_string()),
            CgValue::ListPtr(pointer) => {
                let length = self.temp("lc_len");
                lines.push(format!("%{length} = load i64, ptr {pointer}"));
                (pointer, format!("%{length}"))
            }
            _ => panic!("list comp iterable must be a list"),
        };

        // Allocate result buffer: header + up to len(source) elements.
        let width = self.temp("lc_width");
        lines.push(format!("%{width} = add i64 {len}, 1"));
        let bytes = self.temp("lc_bytes");
        lines.push(format!("%{bytes} = mul i64 %{width}, 8"));
        let ptr = self.temp("lc_ptr");
        lines.push(format!("%{ptr} = call ptr @malloc(i64 %{bytes})"));
        let header_gep = self.temp("lc_header_gep");
        lines.push(format!(
            "%{header_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 0"
        ));
        lines.push(format!("store i64 0, ptr %{header_gep}")); // count = 0

        let count_reg = self.temp("lc_count");
        lines.push(format!("%{count_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{count_reg}"));

        let i_reg = self.temp("lc_i");
        lines.push(format!("%{i_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{i_reg}"));

        let check = self.block("lc_check");
        let body = self.block("lc_body");
        let do_add = self.block("lc_do_add");
        let skip = self.block("lc_skip");
        let done = self.block("lc_done");

        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let i = self.temp("lc_i_load");
        lines.push(format!("%{i} = load i64, ptr %{i_reg}"));
        let cond = self.temp("lc_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{i}, {len}"));
        lines.push(format!("br i1 %{cond}, label %{body}, label %{done}"));

        lines.push(format!("{body}:"));
        let elem_idx = self.temp("lc_elem_idx");
        lines.push(format!("%{elem_idx} = add i64 %{i}, 1"));
        let elem_gep = self.temp("lc_elem_gep");
        lines.push(format!(
            "%{elem_gep} = getelementptr inbounds i64, ptr {base}, i64 %{elem_idx}"
        ));
        let elem_loaded = self.temp("lc_elem_loaded");
        lines.push(format!("%{elem_loaded} = load i64, ptr %{elem_gep}"));
        env.insert(target.to_string(), CgValue::Int(format!("%{elem_loaded}")));

        if let Some(cond_expr) = condition {
            let cond_val = self.expression(lines, cond_expr, env);
            let cond_test = self.truth_test(lines, cond_val);
            lines.push(format!(
                "br i1 %{cond_test}, label %{do_add}, label %{skip}"
            ));
        } else {
            lines.push(format!("br label %{do_add}"));
        }

        lines.push(format!("{do_add}:"));
        let elem_val = self.expression(lines, element, env);
        let elem_val_i = self.as_i64(lines, elem_val);
        let count = self.temp("lc_count_load");
        lines.push(format!("%{count} = load i64, ptr %{count_reg}"));
        let store_idx = self.temp("lc_store_idx");
        lines.push(format!("%{store_idx} = add i64 %{count}, 1"));
        let store_gep = self.temp("lc_store_gep");
        lines.push(format!(
            "%{store_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{store_idx}"
        ));
        lines.push(format!("store i64 {elem_val_i}, ptr %{store_gep}"));
        let next_count = self.temp("lc_next_count");
        lines.push(format!("%{next_count} = add i64 %{count}, 1"));
        lines.push(format!("store i64 %{next_count}, ptr %{count_reg}"));
        lines.push(format!("br label %{skip}"));

        lines.push(format!("{skip}:"));
        let next_i = self.temp("lc_next_i");
        lines.push(format!("%{next_i} = add i64 %{i}, 1"));
        lines.push(format!("store i64 %{next_i}, ptr %{i_reg}"));
        lines.push(format!("br label %{check}"));

        lines.push(format!("{done}:"));
        let final_count = self.temp("lc_final_count");
        lines.push(format!("%{final_count} = load i64, ptr %{count_reg}"));
        lines.push(format!("store i64 %{final_count}, ptr %{header_gep}"));

        if is_set {
            CgValue::IntList {
                ptr,
                len: 0, // placeholder; real count is in the header
                element: Some("set".to_string()),
                bools: false,
            }
        } else {
            CgValue::ListPtr(format!("%{ptr}"))
        }
    }

    /// Builds a dict from `{key: value for target in iterable [if condition]}`.
    /// Only int keys/values and a single `for` clause are supported.
    pub(super) fn dict_comp(
        &mut self,
        lines: &mut Vec<String>,
        key: &Expr,
        value: &Expr,
        target: &str,
        iterable: &Expr,
        condition: &Option<Expr>,
        env: &mut Env,
    ) -> CgValue {
        let source = self.expression(lines, iterable, env);
        let (base, len) = match source {
            CgValue::IntList { ptr, len, .. } => (format!("%{ptr}"), len.to_string()),
            CgValue::ListPtr(pointer) => {
                let length = self.temp("dc_len");
                lines.push(format!("%{length} = load i64, ptr {pointer}"));
                (pointer, format!("%{length}"))
            }
            _ => panic!("dict comp iterable must be a list"),
        };

        // Allocate dict buffer: header + up to 2 * len(source) slots.
        let width = self.temp("dc_width");
        lines.push(format!("%{width} = add i64 {len}, 1"));
        let width2 = self.temp("dc_width2");
        lines.push(format!("%{width2} = mul i64 %{width}, 2"));
        let bytes = self.temp("dc_bytes");
        lines.push(format!("%{bytes} = mul i64 %{width2}, 8"));
        let ptr = self.temp("dc_ptr");
        lines.push(format!("%{ptr} = call ptr @malloc(i64 %{bytes})"));
        let header_gep = self.temp("dc_header_gep");
        lines.push(format!(
            "%{header_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 0"
        ));
        lines.push(format!("store i64 0, ptr %{header_gep}")); // count = 0

        let count_reg = self.temp("dc_count");
        lines.push(format!("%{count_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{count_reg}"));

        let i_reg = self.temp("dc_i");
        lines.push(format!("%{i_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{i_reg}"));

        let check = self.block("dc_check");
        let body = self.block("dc_body");
        let do_add = self.block("dc_do_add");
        let skip = self.block("dc_skip");
        let done = self.block("dc_done");

        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let i = self.temp("dc_i_load");
        lines.push(format!("%{i} = load i64, ptr %{i_reg}"));
        let cond = self.temp("dc_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{i}, {len}"));
        lines.push(format!("br i1 %{cond}, label %{body}, label %{done}"));

        lines.push(format!("{body}:"));
        let elem_idx = self.temp("dc_elem_idx");
        lines.push(format!("%{elem_idx} = add i64 %{i}, 1"));
        let elem_gep = self.temp("dc_elem_gep");
        lines.push(format!(
            "%{elem_gep} = getelementptr inbounds i64, ptr {base}, i64 %{elem_idx}"
        ));
        let elem_loaded = self.temp("dc_elem_loaded");
        lines.push(format!("%{elem_loaded} = load i64, ptr %{elem_gep}"));
        env.insert(target.to_string(), CgValue::Int(format!("%{elem_loaded}")));

        if let Some(cond_expr) = condition {
            let cond_val = self.expression(lines, cond_expr, env);
            let cond_test = self.truth_test(lines, cond_val);
            lines.push(format!(
                "br i1 %{cond_test}, label %{do_add}, label %{skip}"
            ));
        } else {
            lines.push(format!("br label %{do_add}"));
        }

        lines.push(format!("{do_add}:"));
        let key_val = self.expression(lines, key, env);
        let key_i = self.as_i64(lines, key_val);
        let val_val = self.expression(lines, value, env);
        let val_i = self.as_i64(lines, val_val);
        let count = self.temp("dc_count_load");
        lines.push(format!("%{count} = load i64, ptr %{count_reg}"));
        let key_idx = self.temp("dc_key_idx");
        lines.push(format!("%{key_idx} = mul i64 %{count}, 2"));
        let key_off = self.temp("dc_key_off");
        lines.push(format!("%{key_off} = add i64 %{key_idx}, 1"));
        let key_slot = self.temp("dc_key_slot");
        lines.push(format!(
            "%{key_slot} = getelementptr inbounds i64, ptr %{ptr}, i64 %{key_off}"
        ));
        lines.push(format!("store i64 {key_i}, ptr %{key_slot}"));
        let val_idx = self.temp("dc_val_idx");
        lines.push(format!("%{val_idx} = add i64 %{key_idx}, 2"));
        let val_slot = self.temp("dc_val_slot");
        lines.push(format!(
            "%{val_slot} = getelementptr inbounds i64, ptr %{ptr}, i64 %{val_idx}"
        ));
        lines.push(format!("store i64 {val_i}, ptr %{val_slot}"));
        let next_count = self.temp("dc_next_count");
        lines.push(format!("%{next_count} = add i64 %{count}, 1"));
        lines.push(format!("store i64 %{next_count}, ptr %{count_reg}"));
        lines.push(format!("br label %{skip}"));

        lines.push(format!("{skip}:"));
        let next_i = self.temp("dc_next_i");
        lines.push(format!("%{next_i} = add i64 %{i}, 1"));
        lines.push(format!("store i64 %{next_i}, ptr %{i_reg}"));
        lines.push(format!("br label %{check}"));

        lines.push(format!("{done}:"));
        let final_count = self.temp("dc_final_count");
        lines.push(format!("%{final_count} = load i64, ptr %{count_reg}"));
        lines.push(format!("store i64 %{final_count}, ptr %{header_gep}"));

        CgValue::Dict {
            ptr,
            len: 0, // placeholder; real count is in the header
        }
    }

    /// Checks `key in set` via linear search. Returns 1 (true) or 0 (false).
    pub(super) fn set_contains(
        &mut self,
        lines: &mut Vec<String>,
        container: &Expr,
        key: &Expr,
        env: &mut Env,
    ) -> CgValue {
        let CgValue::IntList { ptr, len, .. } = self.expression(lines, container, env) else {
            panic!("set membership needs a set in codegen");
        };
        let key = self.expression(lines, key, env);
        let key_val = self.as_i64(lines, key);

        let result_reg = self.temp("set_result");
        lines.push(format!("%{result_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{result_reg}")); // default: not found

        let count = self.temp("set_count");
        lines.push(format!("%{count} = load i64, ptr %{ptr}"));
        let i_reg = self.temp("set_i");
        lines.push(format!("%{i_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{i_reg}"));
        let check = self.block("set_check");
        let body = self.block("set_body");
        let done = self.block("set_done");
        let found = self.block("set_found");
        let next = self.block("set_next");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let i = self.temp("set_i_load");
        lines.push(format!("%{i} = load i64, ptr %{i_reg}"));
        let cond = self.temp("set_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{i}, %{count}"));
        lines.push(format!("br i1 %{cond}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let elem_idx = self.temp("set_elem_idx");
        lines.push(format!("%{elem_idx} = add i64 %{i}, 1"));
        let elem_gep = self.temp("set_elem_gep");
        lines.push(format!(
            "%{elem_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{elem_idx}"
        ));
        let stored = self.temp("set_stored");
        lines.push(format!("%{stored} = load i64, ptr %{elem_gep}"));
        let eq = self.temp("set_eq");
        lines.push(format!("%{eq} = icmp eq i64 %{stored}, {key_val}"));
        lines.push(format!("br i1 %{eq}, label %{found}, label %{next}"));
        lines.push(format!("{found}:"));
        lines.push(format!("store i64 1, ptr %{result_reg}"));
        lines.push(format!("br label %{done}"));
        lines.push(format!("{next}:"));
        let next_i = self.temp("set_next_i");
        lines.push(format!("%{next_i} = add i64 %{i}, 1"));
        lines.push(format!("store i64 %{next_i}, ptr %{i_reg}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        let loaded = self.temp("set_loaded");
        lines.push(format!("%{loaded} = load i64, ptr %{result_reg}"));
        CgValue::Bool(loaded)
    }

    /// Emits bounds-checked indexing into an integer list and returns the
    /// element slot pointer. Negative indices follow Python semantics.
    pub(super) fn list_slot(
        &mut self,
        lines: &mut Vec<String>,
        container: &Expr,
        index: &Expr,
        env: &mut Env,
    ) -> (String, bool) {
        let value = self.expression(lines, container, env);
        let (base, len, bools) = match value {
            CgValue::IntList {
                ptr, len, bools, ..
            } => (format!("%{ptr}"), len.to_string(), bools),
            CgValue::ListPtr(pointer) => {
                let length = self.temp("len");
                lines.push(format!("%{length} = load i64, ptr {pointer}"));
                (pointer, format!("%{length}"), false)
            }
            _ => panic!("subscript needs a list in codegen"),
        };
        let idx = self.expression(lines, index, env).as_int();
        let idx_slot = self.temp("idx");
        lines.push(format!("%{idx_slot} = alloca i64"));
        lines.push(format!("store i64 {idx}, ptr %{idx_slot}"));
        let negative = self.temp("negative");
        lines.push(format!("%{negative} = icmp slt i64 {idx}, 0"));
        let adjust = self.block("idx_adjust");
        let check = self.block("idx_check");
        lines.push(format!(
            "br i1 %{negative}, label %{adjust}, label %{check}"
        ));
        lines.push(format!("{adjust}:"));
        let fixed = self.temp("fixed");
        lines.push(format!("%{fixed} = add i64 {idx}, {len}"));
        lines.push(format!("store i64 %{fixed}, ptr %{idx_slot}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let pos = self.temp("pos");
        lines.push(format!("%{pos} = load i64, ptr %{idx_slot}"));
        let low = self.temp("low");
        lines.push(format!("%{low} = icmp slt i64 %{pos}, 0"));
        let high = self.temp("high");
        lines.push(format!("%{high} = icmp sge i64 %{pos}, {len}"));
        let bad = self.temp("bad");
        lines.push(format!("%{bad} = or i1 %{low}, %{high}"));
        let ok = self.block("idx_ok");
        let err = self.block("idx_err");
        lines.push(format!("br i1 %{bad}, label %{err}, label %{ok}"));
        lines.push(format!("{err}:"));
        let message = self.string_global("IndexError: list index out of range\n");
        lines.push(format!("call i32 (ptr, ...) @printf(ptr @{message})"));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
        lines.push(format!("{ok}:"));
        let offset = self.temp("offset");
        lines.push(format!("%{offset} = add i64 %{pos}, 1"));
        let slot = self.temp("slot");
        lines.push(format!(
            "%{slot} = getelementptr inbounds i64, ptr {base}, i64 %{offset}"
        ));
        (format!("%{slot}"), bools)
    }

    /// Reads an integer list element at an index.
    pub(super) fn subscript(
        &mut self,
        lines: &mut Vec<String>,
        container: &Expr,
        index: &Expr,
        env: &mut Env,
    ) -> CgValue {
        if let Expr::Slice { start, stop, step } = index {
            if step.is_some() {
                panic!("slice with a step is not compiled");
            }
            return self.slice_expr(lines, container, start, stop, env);
        }
        let container_value = self.expression(lines, container, env);
        if let CgValue::Dict { .. } = container_value {
            return self.dict_get(lines, container, index, env);
        }
        if let CgValue::IntList {
            element: Some(set_tag),
            ..
        } = &container_value
        {
            if set_tag == "set" {
                return self.set_contains(lines, container, index, env);
            }
        }
        let (slot, bools) = self.list_slot(lines, container, index, env);
        let loaded = self.temp("loaded");
        lines.push(format!("%{loaded} = load i64, ptr {slot}"));
        if bools {
            CgValue::Bool(format!("%{loaded}"))
        } else {
            CgValue::Int(format!("%{loaded}"))
        }
    }

    /// Produces a new list from `container[start:stop]` (no step). Elements
    /// are copied into a freshly allocated record, so the result is an
    /// independent `IntList`. Negative bounds follow Python semantics.
    pub(super) fn slice_expr(
        &mut self,
        lines: &mut Vec<String>,
        container: &Expr,
        start: &Option<Box<Expr>>,
        stop: &Option<Box<Expr>>,
        env: &mut Env,
    ) -> CgValue {
        let CgValue::IntList {
            ptr, len, bools, ..
        } = self.expression(lines, container, env)
        else {
            panic!("slice needs a list");
        };
        let base = format!("%{ptr}");
        let len_val = len;

        let start_reg = self.temp("slice_start");
        lines.push(format!("%{start_reg} = alloca i64"));
        if let Some(s) = start {
            let start_value = self.expression(lines, s, env);
            let s_val = self.as_i64(lines, start_value);
            lines.push(format!("store i64 {s_val}, ptr %{start_reg}"));
        } else {
            lines.push(format!("store i64 0, ptr %{start_reg}"));
        }
        let stop_reg = self.temp("slice_stop");
        lines.push(format!("%{stop_reg} = alloca i64"));
        if let Some(s) = stop {
            let stop_value = self.expression(lines, s, env);
            let s_val = self.as_i64(lines, stop_value);
            lines.push(format!("store i64 {s_val}, ptr %{stop_reg}"));
        } else {
            lines.push(format!("store i64 {len_val}, ptr %{stop_reg}"));
        }

        // Normalise les bornes négatives : x < 0 ? x + len : x.
        for reg in [&start_reg, &stop_reg] {
            let raw = self.temp("slice_raw");
            lines.push(format!("%{raw} = load i64, ptr %{reg}"));
            let neg = self.temp("slice_neg");
            lines.push(format!("%{neg} = icmp slt i64 %{raw}, 0"));
            let fixed = self.temp("slice_fixed");
            lines.push(format!("%{fixed} = add i64 %{raw}, {len_val}"));
            let chosen = self.temp("slice_chosen");
            lines.push(format!(
                "%{chosen} = select i1 %{neg}, i64 %{fixed}, i64 %{raw}"
            ));
            lines.push(format!("store i64 %{chosen}, ptr %{reg}"));
        }

        // Bornes : clamp dans [0, len].
        for reg in [&start_reg, &stop_reg] {
            let val = self.temp("slice_val");
            lines.push(format!("%{val} = load i64, ptr %{reg}"));
            let low = self.temp("slice_low");
            lines.push(format!("%{low} = icmp slt i64 %{val}, 0"));
            let clamped = self.temp("slice_clamped");
            lines.push(format!("%{clamped} = select i1 %{low}, i64 0, i64 %{val}"));
            let high = self.temp("slice_high");
            lines.push(format!("%{high} = icmp sgt i64 %{clamped}, {len_val}"));
            let clamped2 = self.temp("slice_clamped2");
            lines.push(format!(
                "%{clamped2} = select i1 %{high}, i64 {len_val}, i64 %{clamped}"
            ));
            lines.push(format!("store i64 %{clamped2}, ptr %{reg}"));
        }

        // Taille = stop - start.
        let s = self.temp("slice_s");
        lines.push(format!("%{s} = load i64, ptr %{start_reg}"));
        let e = self.temp("slice_e");
        lines.push(format!("%{e} = load i64, ptr %{stop_reg}"));
        let size = self.temp("slice_size");
        lines.push(format!("%{size} = sub i64 %{e}, %{s}"));
        let size_neg = self.temp("slice_size_neg");
        lines.push(format!("%{size_neg} = icmp slt i64 %{size}, 0"));
        let size0 = self.temp("slice_size0");
        lines.push(format!(
            "%{size0} = select i1 %{size_neg}, i64 0, i64 %{size}"
        ));
        let size_val = format!("%{size0}");

        // Alloue le nouveau enregistrement (header + size éléments).
        let width = self.temp("slice_width");
        lines.push(format!("%{width} = add i64 {size_val}, 1"));
        let bytes = self.temp("slice_bytes");
        lines.push(format!("%{bytes} = mul i64 %{width}, 8"));
        let new_ptr = self.temp("slice_new_ptr");
        lines.push(format!("%{new_ptr} = call ptr @malloc(i64 %{bytes})"));
        let header = self.temp("slice_header");
        lines.push(format!(
            "%{header} = getelementptr inbounds i64, ptr %{new_ptr}, i64 0"
        ));
        lines.push(format!("store i64 {size_val}, ptr %{header}"));

        // Boucle de copie : pour i de 0 à size-1, copier container[start+i] vers new[i+1].
        let i_reg = self.temp("slice_i");
        lines.push(format!("%{i_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{i_reg}"));
        let copy_check = self.block("slice_copy_check");
        let copy_body = self.block("slice_copy_body");
        let copy_done = self.block("slice_copy_done");
        lines.push(format!("br label %{copy_check}"));
        lines.push(format!("{copy_check}:"));
        let i_val = self.temp("slice_i_val");
        lines.push(format!("%{i_val} = load i64, ptr %{i_reg}"));
        let copy_cond = self.temp("slice_copy_cond");
        lines.push(format!("%{copy_cond} = icmp slt i64 %{i_val}, {size_val}"));
        lines.push(format!(
            "br i1 %{copy_cond}, label %{copy_body}, label %{copy_done}"
        ));
        lines.push(format!("{copy_body}:"));
        // src = start + i
        let src_idx = self.temp("slice_src_idx");
        lines.push(format!("%{src_idx} = add i64 %{s}, %{i_val}"));
        let src_off = self.temp("slice_src_off");
        lines.push(format!("%{src_off} = add i64 %{src_idx}, 1"));
        let src_slot = self.temp("slice_src_slot");
        lines.push(format!(
            "%{src_slot} = getelementptr inbounds i64, ptr {base}, i64 %{src_off}"
        ));
        let src_loaded = self.temp("slice_src_loaded");
        lines.push(format!("%{src_loaded} = load i64, ptr %{src_slot}"));
        // dst = new_ptr + i + 1
        let dst_off = self.temp("slice_dst_off");
        lines.push(format!("%{dst_off} = add i64 %{i_val}, 1"));
        let dst_slot = self.temp("slice_dst_slot");
        lines.push(format!(
            "%{dst_slot} = getelementptr inbounds i64, ptr %{new_ptr}, i64 %{dst_off}"
        ));
        lines.push(format!("store i64 %{src_loaded}, ptr %{dst_slot}"));
        // i += 1
        let i_next = self.temp("slice_i_next");
        lines.push(format!("%{i_next} = add i64 %{i_val}, 1"));
        lines.push(format!("store i64 %{i_next}, ptr %{i_reg}"));
        lines.push(format!("br label %{copy_check}"));
        lines.push(format!("{copy_done}:"));

        CgValue::ListPtr(format!("%{new_ptr}"))
    }

    /// Stores an integer value into `object[index]` after bounds checking,
    /// shared by item assignment and the augmented assignment targets.
    pub(super) fn set_slot(
        &mut self,
        lines: &mut Vec<String>,
        object: &str,
        index: &Expr,
        value: CgValue,
        env: &mut Env,
    ) {
        let target = Expr::Name(object.to_string());
        let (slot, _) = self.list_slot(lines, &target, index, env);
        let value = value.as_int();
        lines.push(format!("store i64 {value}, ptr {slot}"));
        if let Some(CgValue::IntList { bools, .. }) = env.get_mut(object) {
            *bools = false;
        }
    }
}
