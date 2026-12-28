use super::*;

impl Generator {
    pub(super) fn module(&mut self, items: &[Item]) -> String {
        let mut body = Vec::new();
        let mut functions = Vec::new();
        let mut classes = Vec::new();
        for item in items {
            match item {
                Item::Function(function) => functions.push(function.clone()),
                Item::Class(class) => classes.push(class.clone()),
                Item::Stmt(statement) => body.push(statement.clone()),
            }
        }
        for class in &classes {
            self.classes.insert(class.name.clone(), class_info(class));
            for method in class
                .methods
                .iter()
                .filter(|method| method.name != "__init__")
            {
                let synthetic = synthetic_method(class, method);
                self.methods.insert(
                    (class.name.clone(), method.name.clone()),
                    synthetic.name.clone(),
                );
                self.signatures
                    .insert(synthetic.name.clone(), synthetic.parameters.clone());
                let mut pointer_parameters = synthetic.string_parameters.clone();
                pointer_parameters.extend(synthetic.list_parameters.clone());
                pointer_parameters.extend(
                    synthetic
                        .instance_parameters
                        .iter()
                        .map(|(parameter, _)| parameter.clone()),
                );
                self.pointer_signatures
                    .insert(synthetic.name.clone(), pointer_parameters);
                if let Some(kind) = pointer_return(&synthetic) {
                    self.pointer_returns.insert(synthetic.name.clone(), kind);
                }
            }
            if let Some(init) = class
                .methods
                .iter()
                .find(|method| method.name == "__init__")
            {
                self.signatures.insert(
                    class.name.clone(),
                    init.parameters.iter().skip(1).cloned().collect(),
                );
                self.pointer_signatures
                    .insert(class.name.clone(), init.string_parameters.clone());
            }
        }
        for function in &functions {
            self.signatures
                .insert(function.name.clone(), function.parameters.clone());
            let mut pointer_parameters = function.string_parameters.clone();
            pointer_parameters.extend(function.list_parameters.clone());
            pointer_parameters.extend(
                function
                    .instance_parameters
                    .iter()
                    .filter(|(_, class)| self.classes.contains_key(class))
                    .map(|(parameter, _)| parameter.clone()),
            );
            self.pointer_signatures
                .insert(function.name.clone(), pointer_parameters);
            if let Some(kind) = pointer_return(function) {
                self.pointer_returns.insert(function.name.clone(), kind);
            }
        }
        let mut function_lines = Vec::new();
        for class in &classes {
            function_lines.extend(self.constructor(class));
            for method in class
                .methods
                .iter()
                .filter(|method| method.name != "__init__")
            {
                function_lines.extend(self.function(&synthetic_method(class, method)));
            }
        }
        for function in &functions {
            function_lines.extend(self.function(function));
        }
        for (name, lines) in &self.lambdas {
            self.signatures.insert(name.clone(), Vec::new());
            function_lines.extend(lines.clone());
        }
        let nested_count = self.nested_functions.len();
        for i in 0..nested_count {
            let (synth_name, mut function) = self.nested_functions[i].clone();
            // The function is defined under its synthetic name so calls
            // resolve to it.
            function.name = synth_name.clone();
            self.signatures
                .insert(synth_name.clone(), function.parameters.clone());
            let mut pointer_parameters = function.string_parameters.clone();
            pointer_parameters.extend(function.list_parameters.clone());
            pointer_parameters.extend(
                function
                    .instance_parameters
                    .iter()
                    .map(|(parameter, _)| parameter.clone()),
            );
            self.pointer_signatures
                .insert(synth_name.clone(), pointer_parameters);
            if let Some(kind) = pointer_return(&function) {
                self.pointer_returns.insert(synth_name.clone(), kind);
            }
            function_lines.extend(self.function(&function));
        }
        // Built-in math functions (linked by `import math` / `from math import ...`).
        // floor(x) on i64 is the identity (floor of an integer is itself).
        self.signatures
            .insert("rune_math_floor".to_string(), vec!["x".to_string()]);
        self.pointer_signatures
            .insert("rune_math_floor".to_string(), Vec::new());
        function_lines.extend(self.math_floor());
        // Built-in string methods (linked by `'a'.upper()` etc.).
        self.signatures
            .insert("rune_str_upper".to_string(), vec!["s".to_string()]);
        self.pointer_signatures
            .insert("rune_str_upper".to_string(), Vec::new());
        function_lines.extend(self.str_upper());
        // Built-in `open()` returns a file object (`rune_file` instance with
        // `__enter__`/`__exit__`). `__exit__` is a no-op: the file is closed
        // when the process exits.
        let file_class = crate::core::syntax::ast::Class {
            name: "rune_file".to_string(),
            bases: Vec::new(),
            attributes: Vec::new(),
            methods: vec![
                crate::core::syntax::ast::Function {
                    name: "__enter__".to_string(),
                    parameters: Vec::new(),
                    defaults: Vec::new(),
                    keyword_only: Vec::new(),
                    vararg: None,
                    kwarg: None,
                    string_parameters: Vec::new(),
                    list_parameters: Vec::new(),
                    instance_parameters: vec![("self".to_string(), "rune_file".to_string())],
                    body: vec![crate::core::syntax::ast::Stmt::Return(crate::core::syntax::ast::Expr::Name(
                        "self".to_string(),
                    ))],
                },
                crate::core::syntax::ast::Function {
                    name: "__exit__".to_string(),
                    parameters: vec!["etype".to_string(), "value".to_string(), "tb".to_string()],
                    defaults: vec![None, None, None],
                    keyword_only: Vec::new(),
                    vararg: None,
                    kwarg: None,
                    string_parameters: Vec::new(),
                    list_parameters: Vec::new(),
                    instance_parameters: vec![("self".to_string(), "rune_file".to_string())],
                    body: Vec::new(),
                },
            ],
        };
        for method in file_class.methods.iter() {
            let synthetic = synthetic_method(&file_class, method);
            self.methods.insert(
                ("rune_file".to_string(), method.name.clone()),
                synthetic.name.clone(),
            );
            self.signatures
                .insert(synthetic.name.clone(), synthetic.parameters.clone());
            let mut pointer_parameters = synthetic.string_parameters.clone();
            pointer_parameters.extend(synthetic.list_parameters.clone());
            pointer_parameters.extend(
                synthetic
                    .instance_parameters
                    .iter()
                    .map(|(parameter, _)| parameter.clone()),
            );
            self.pointer_signatures
                .insert(synthetic.name.clone(), pointer_parameters);
            if let Some(kind) = pointer_return(&synthetic) {
                self.pointer_returns.insert(synthetic.name.clone(), kind);
            }
            function_lines.extend(self.function(&synthetic));
        }
        self.classes
            .insert("rune_file".to_string(), class_info(&file_class));
        // `rune_file_open(path) -> ptr` file handle.
        self.signatures
            .insert("rune_file_open".to_string(), vec!["path".to_string()]);
        self.pointer_signatures
            .insert("rune_file_open".to_string(), vec!["path".to_string()]);
        function_lines.extend(self.file_open());
        let main_lines = self.main(&body);
        let lines = vec![
            "@rune_fmt = private constant [6 x i8] c\"%lld\\0A\\00\"".to_string(),
            "@rune_fmt_raw = private constant [5 x i8] c\"%lld\\00\"".to_string(),
            "@rune_fmt_f = private constant [3 x i8] c\"%g\\00\"".to_string(),
            "@rune_str_fmt = private constant [4 x i8] c\"%s\\0A\\00\"".to_string(),
            "@rune_str_raw = private constant [3 x i8] c\"%s\\00\"".to_string(),
            "declare i32 @printf(ptr, ...)".to_string(),
            "declare i32 @snprintf(ptr, i64, ptr, ...)".to_string(),
            "declare ptr @malloc(i64)".to_string(),
            "declare ptr @strcat(ptr, ptr)".to_string(),
            "declare i64 @strlen(ptr)".to_string(),
            "declare ptr @realloc(ptr, i64)".to_string(),
            "declare void @exit(i32)".to_string(),
            "@rune_file_mode_r = private constant [2 x i8] c\"r\\00\"".to_string(),
            "declare ptr @fopen(ptr, ptr)".to_string(),
        ];
        let mut output = self.str_globals.clone();
        output.extend(lines);
        output.extend(function_lines);
        output.extend(main_lines);
        output.join("\n") + "\n"
    }

    pub(super) fn function(&mut self, function: &Function) -> Vec<String> {
        let name = symbol(&function.name);
        let parameters: Vec<String> = function
            .parameters
            .iter()
            .map(|parameter| {
                let instance = function
                    .instance_parameters
                    .iter()
                    .any(|(name, class)| name == parameter && self.classes.contains_key(class));
                let kind = if function.string_parameters.contains(parameter)
                    || function.list_parameters.contains(parameter)
                    || instance
                {
                    "ptr"
                } else {
                    "i64"
                };
                format!("{kind} %{}", sanitize(parameter))
            })
            .collect();
        let mut lines = vec![
            format!("define i64 @{name}({}) {{", parameters.join(", ")),
            "entry:".to_string(),
            "%retval = alloca i64".to_string(),
            "store i64 0, ptr %retval".to_string(),
        ];
        // Slot pour l'exception courante, utilisé par `raise` et bare `raise`.
        let exc_slot = self.temp("exc_slot");
        lines.push(format!("%{} = alloca i64", exc_slot));
        lines.push(format!("store i64 0, ptr %{}", exc_slot));
        self.exception_slot = Some(format!("%{}", exc_slot));
        let mut env = Env::new();
        for parameter in &function.parameters {
            let value = format!("%{}", sanitize(parameter));
            let instance = function
                .instance_parameters
                .iter()
                .find(|(name, class)| name == parameter && self.classes.contains_key(class));
            let value = if function.string_parameters.contains(parameter) {
                CgValue::StrPtr(value)
            } else if function.list_parameters.contains(parameter) {
                CgValue::ListPtr(value)
            } else if let Some((_, class)) = instance {
                CgValue::Instance {
                    class: class.clone(),
                    pointer: value,
                }
            } else {
                CgValue::Int(value)
            };
            env.insert(parameter.clone(), value);
        }
        let exit = self.block("exit");
        self.overflow_used = false;
        let terminated = self.statements(&mut lines, &function.body, &mut env, &exit);
        self.close_function(&mut lines, terminated, &exit);
        lines
    }

    /// Emits the built-in `math.floor` function: `floor(i64)` is the identity.
    pub(super) fn math_floor(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let exit = self.block("exit");
        let mut lines = vec![
            "define i64 @rune_math_floor(i64 %x) {".to_string(),
            "entry:".to_string(),
            "%retval = alloca i64".to_string(),
            "store i64 0, ptr %retval".to_string(),
        ];
        let exc_slot = self.temp("exc_slot");
        lines.push(format!("%{} = alloca i64", exc_slot));
        lines.push(format!("store i64 0, ptr %{}", exc_slot));
        self.exception_slot = Some(format!("%{}", exc_slot));
        // floor(x) == x for integers: store the argument into the result slot,
        // then branch to exit.
        lines.push("store i64 %x, ptr %retval".to_string());
        lines.push(format!("br label %{exit}"));
        self.close_function(&mut lines, false, &exit);
        lines
    }

    /// Emits the built-in `str.upper()` method: copies the input string to a
    /// freshly allocated buffer and converts lowercase ASCII letters to
    /// uppercase in place.
    pub(super) fn str_upper(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let exit = self.block("exit");
        let done = self.block("done");
        let loop_lbl = self.block("loop");
        let body = self.block("body");
        let mut lines = vec![
            "define ptr @rune_str_upper(ptr %s) {".to_string(),
            "entry:".to_string(),
            "%retval = alloca ptr".to_string(),
            "store ptr null, ptr %retval".to_string(),
        ];
        let exc_slot = self.temp("exc_slot");
        lines.push(format!("%{} = alloca i64", exc_slot));
        lines.push(format!("store i64 0, ptr %{}", exc_slot));
        self.exception_slot = Some(format!("%{}", exc_slot));
        // %len = call i64 @strlen(ptr %s)
        let len = self.temp("len");
        lines.push(format!("%{len} = call i64 @strlen(ptr %s)"));
        // %buf_len = add i64 %len, 1  (room for the null terminator)
        let buf_len = self.temp("buf_len");
        lines.push(format!("%{buf_len} = add i64 %{len}, 1"));
        // %buf = call ptr @malloc(i64 %buf_len)
        let buf = self.temp("buf");
        lines.push(format!("%{buf} = call ptr @malloc(i64 %{buf_len})"));
        // store i8 0, ptr %buf  (make it an empty string so strcat works)
        lines.push(format!("store i8 0, ptr %{buf}"));
        // %cpy = call ptr @strcat(ptr %buf, ptr %s)  (buf starts empty -> copies s)
        let cpy = self.temp("cpy");
        lines.push(format!("%{cpy} = call ptr @strcat(ptr %{buf}, ptr %s)"));
        // %i = alloca i64; store i64 0, ptr %i
        let i_reg = self.temp("i");
        lines.push(format!("%{i_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{i_reg}"));
        // br label %loop
        lines.push(format!("br label %{loop_lbl}"));
        // loop:
        lines.push(format!("{loop_lbl}:"));
        let i_val = self.temp("i_val");
        lines.push(format!("%{i_val} = load i64, ptr %{i_reg}"));
        // %cond = icmp slt i64 %i_val, %len
        let cond = self.temp("cond");
        lines.push(format!("%{cond} = icmp slt i64 %{i_val}, %{len}"));
        // br i1 %cond, label %body, label %done
        lines.push(format!("br i1 %{cond}, label %{body}, label %{done}"));
        // body:
        lines.push(format!("{body}:"));
        // %char_ptr = getelementptr inbounds i8, ptr %buf, i64 %i_val
        let char_ptr = self.temp("char_ptr");
        lines.push(format!(
            "%{char_ptr} = getelementptr inbounds i8, ptr %{buf}, i64 %{i_val}"
        ));
        // %char = load i8, ptr %char_ptr
        let char_v = self.temp("char");
        lines.push(format!("%{char_v} = load i8, ptr %{char_ptr}"));
        // %is_lower = icmp sge i8 %char, 97   ('a')
        let is_lower = self.temp("islower");
        lines.push(format!("%{is_lower} = icmp sge i8 %{char_v}, 97"));
        // %is_upper_bound = icmp sle i8 %char, 122  ('z')
        let is_upper_b = self.temp("isupperb");
        lines.push(format!("%{is_upper_b} = icmp sle i8 %{char_v}, 122"));
        // %should_convert = and i1 %is_lower, %is_upper_b
        let should_conv = self.temp("shouldconv");
        lines.push(format!(
            "%{should_conv} = and i1 %{is_lower}, %{is_upper_b}"
        ));
        // %tmp_sub = sub i8 %char_v, 32
        let tmp_sub = self.temp("tmp_sub");
        lines.push(format!("%{tmp_sub} = sub i8 %{char_v}, 32"));
        // %new_char = select i1 %should_convert, i8 %tmp_sub, i8 %char_v
        let new_char = self.temp("newchar");
        lines.push(format!(
            "%{new_char} = select i1 %{should_conv}, i8 %{tmp_sub}, i8 %{char_v}"
        ));
        // store i8 %new_char, ptr %char_ptr
        lines.push(format!("store i8 %{new_char}, ptr %{char_ptr}"));
        // %i_next = add i64 %i_val, 1
        let i_next = self.temp("i_next");
        lines.push(format!("%{i_next} = add i64 %{i_val}, 1"));
        // store i64 %i_next, ptr %i_reg
        lines.push(format!("store i64 %{i_next}, ptr %{i_reg}"));
        // br label %loop
        lines.push(format!("br label %{loop_lbl}"));
        // done:
        lines.push(format!("{done}:"));
        // store ptr %buf, ptr %retval
        lines.push(format!("store ptr %{buf}, ptr %retval"));
        // br label %exit
        lines.push(format!("br label %{exit}"));
        // exit:
        lines.push(format!("{exit}:"));
        let result = self.temp("result");
        lines.push(format!("%{result} = load ptr, ptr %retval"));
        lines.push(format!("ret ptr %{result}"));
        lines.push("}".to_string());
        lines
    }

    /// Emits the built-in `rune_file_open(path) -> ptr`: opens the file in
    /// read mode and returns its handle as an opaque pointer.
    pub(super) fn file_open(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let exit = self.block("exit");
        let mut lines = vec![
            "define ptr @rune_file_open(ptr %path) {".to_string(),
            "entry:".to_string(),
            "%retval = alloca ptr".to_string(),
            "store ptr null, ptr %retval".to_string(),
        ];
        // %mode = getelementptr @rune_file_mode_r
        let mode = self.temp("mode");
        lines.push(format!(
            "%{mode} = getelementptr inbounds [2 x i8], ptr @rune_file_mode_r, i64 0, i64 0"
        ));
        // %file = call ptr @fopen(ptr %path, ptr %mode)
        let call = self.temp("call");
        lines.push(format!("%{call} = call ptr @fopen(ptr %path, ptr %{mode})"));
        // store ptr %file, ptr %retval
        lines.push(format!("store ptr %{call}, ptr %retval"));
        // br label %exit
        lines.push(format!("br label %{exit}"));
        // exit:
        lines.push(format!("{exit}:"));
        let result = self.temp("result");
        lines.push(format!("%{result} = load ptr, ptr %retval"));
        lines.push(format!("ret ptr %{result}"));
        lines.push("}".to_string());
        lines
    }

    pub(super) fn main(&mut self, body: &[Stmt]) -> Vec<String> {
        let mut lines = vec![
            "define i64 @main() {".to_string(),
            "entry:".to_string(),
            "%retval = alloca i64".to_string(),
            "store i64 0, ptr %retval".to_string(),
        ];
        // Slot pour l'exception courante, utilisé par `raise` et bare `raise`.
        let exc_slot = self.temp("exc_slot");
        lines.push(format!("%{} = alloca i64", exc_slot));
        lines.push(format!("store i64 0, ptr %{}", exc_slot));
        self.exception_slot = Some(format!("%{}", exc_slot));
        let exit = self.block("exit");
        self.overflow_used = false;
        let terminated = self.statements(&mut lines, body, &mut Env::new(), &exit);
        self.close_function(&mut lines, terminated, &exit);
        lines
    }

    /// Appends the shared overflow block of the current function. Integer
    /// arithmetic overflows i64, while CPython integers are unbounded, so
    /// the compiled path stops with a documented error instead of a wrong
    /// wrapped result.
    pub(super) fn overflow_block(&mut self, lines: &mut Vec<String>) {
        if !self.overflow_used {
            return;
        }
        let message = self.string_global("OverflowError: integer overflow\n");
        lines.push("overflow:".to_string());
        lines.push(format!("call i32 (ptr, ...) @printf(ptr @{message})"));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
    }

    pub(super) fn close_function(&mut self, lines: &mut Vec<String>, terminated: bool, exit: &str) {
        if !terminated {
            lines.push(format!("br label %{exit}"));
        }
        lines.push(format!("{exit}:"));
        let value = self.temp("result");
        lines.push(format!("%{value} = load i64, ptr %retval"));
        lines.push(format!("ret i64 %{value}"));
        self.overflow_block(lines);
        lines.push("}".to_string());
    }
}
