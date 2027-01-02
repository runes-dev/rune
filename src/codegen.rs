use crate::ast::{BinaryOp, Class, Expr, Function, Item, Stmt};
use std::collections::HashMap;

pub fn emit_ir(items: &[Item]) -> String {
    let mut generator = Generator::default();
    generator.module(items)
}

static PANIC_HOOK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Emits IR, or `None` when the codegen cannot lower the source. The native
/// path is an optimization: a source it cannot compile runs in the
/// interpreter, so a routing gap must decline instead of crashing.
pub fn try_emit_ir(items: &[Item]) -> Option<String> {
    let _guard = PANIC_HOOK_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| emit_ir(items)));
    std::panic::set_hook(hook);
    result.ok()
}

#[derive(Clone, Debug, PartialEq)]
enum CgValue {
    Int(String),
    /// An i64 that holds 0 or 1 and prints as `False` or `True`.
    Bool(String),
    /// The None literal; it never materializes as an LLVM value, so the
    /// native uses are printing it and testing its falsiness.
    None,
    Str(String),
    StrPtr(String),
    IntList {
        ptr: String,
        len: usize,
        element: Option<String>,
        /// Whether every element is a bool, so subscripting prints True/False.
        bools: bool,
    },
    /// A dict with int keys and int values, stored as key1, value1, key2, value2, ...
    /// `len` is the number of entries.
    Dict {
        ptr: String,
        len: usize,
    },
    /// A compiled lambda function: `name` is the synthetic function symbol,
    /// `pointer` is its entry point register.
    Fn {
        name: String,
        pointer: String,
    },
    /// An IEEE-754 double-precision float value held in an LLVM double register.
    Float(String),
    ListPtr(String),
    Instance {
        class: String,
        pointer: String,
    },
    /// A heap exception object bound by `except Type as name`. Only printing
    /// it is lowered; every other use declines, because the compiled path has
    /// no attributes, no arguments tuple and no traceback yet.
    Exception {
        pointer: String,
    },
    /// A literal list held through a stable pointer slot, for a variable that
    /// `append` may grow inside a loop. Growth moves the buffer, so the slot
    /// is allocated where the variable is bound and every use reloads the
    /// current buffer from it. `buffer_key` is the pointer temp of the buffer
    /// as last known to codegen, for the capacity and escape records.
    ListSlot {
        slot: String,
        buffer_key: String,
        bools: bool,
        /// Whether the compile-time length is known to start empty, so the
        /// first appended value decides the bool-ness.
        empty: bool,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum PointerReturn {
    Text,
    List,
}

impl CgValue {
    fn matches_builtin_type(&self, name: &str) -> Option<bool> {
        let result = match name {
            "int" => matches!(self, CgValue::Int(_) | CgValue::Bool(_)),
            "bool" => matches!(self, CgValue::Bool(_)),
            "float" => matches!(self, CgValue::Float(_)),
            "str" => matches!(self, CgValue::Str(_) | CgValue::StrPtr(_)),
            "list" => matches!(
                self,
                CgValue::IntList { .. } | CgValue::ListPtr(_) | CgValue::ListSlot { .. }
            ),
            "dict" => matches!(self, CgValue::Dict { .. }),
            "tuple" => false, // no tuple runtime value in native CgValue today
            "range" => false, // range lowered to list in native path
            "object" => true,
            "function" => matches!(self, CgValue::Fn { .. }),
            _ => return None,
        };
        Some(result)
    }

    fn as_int(&self) -> String {
        match self {
            CgValue::Int(value) => value.clone(),
            CgValue::Bool(value) => value.clone(),
            _ => panic!("expected int value in codegen"),
        }
    }

    fn llvm_type(&self) -> &'static str {
        match self {
            CgValue::Int(_) | CgValue::Bool(_) => "i64",
            CgValue::Exception { .. } | CgValue::ListSlot { .. } => "ptr",
            // None never materializes as an LLVM value; the placeholder is
            // guarded by the as_int panics on every arithmetic path.
            CgValue::None => "i64",
            CgValue::Float(_) => "double",
            CgValue::Str(_)
            | CgValue::StrPtr(_)
            | CgValue::IntList { .. }
            | CgValue::Dict { .. }
            | CgValue::Fn { .. }
            | CgValue::ListPtr(_)
            | CgValue::Instance { .. } => "ptr",
        }
    }

    /// Renders the value as an LLVM operand of `llvm_type()`.
    fn operand(&self) -> String {
        match self {
            CgValue::None => unreachable!("None has no LLVM operand"),
            CgValue::Exception { pointer } => pointer.clone(),
            // A slotted list reaches operands through a load, never directly.
            CgValue::ListSlot { .. } => panic!("a slotted list has no operand"),
            CgValue::Str(global) => format!("@{global}"),
            CgValue::Int(value)
            | CgValue::Bool(value)
            | CgValue::Float(value)
            | CgValue::StrPtr(value)
            | CgValue::ListPtr(value) => value.clone(),
            CgValue::IntList { ptr, .. } | CgValue::Dict { ptr, .. } => format!("%{ptr}"),
            CgValue::Fn { pointer, .. } | CgValue::Instance { pointer, .. } => pointer.clone(),
        }
    }

    /// Replaces the underlying register of a merged value.
    fn with_register(&self, register: String) -> CgValue {
        let value = format!("%{register}");
        match self {
            CgValue::Int(_) => CgValue::Int(value),
            CgValue::Bool(_) => CgValue::Bool(value),
            CgValue::ListSlot { .. } => panic!("a slotted list cannot merge"),
            CgValue::Float(_) => CgValue::Float(value),
            CgValue::Str(_) | CgValue::StrPtr(_) => CgValue::StrPtr(value),
            CgValue::None => CgValue::None,
            CgValue::Exception { .. } => CgValue::Exception { pointer: value },
            CgValue::IntList {
                len,
                element,
                bools,
                ..
            } => CgValue::IntList {
                ptr: register,
                len: *len,
                element: element.clone(),
                bools: *bools,
            },
            CgValue::Dict { len, .. } => CgValue::Dict {
                ptr: register,
                len: *len,
            },
            CgValue::Fn { name, .. } => CgValue::Fn {
                name: name.clone(),
                pointer: value,
            },
            CgValue::ListPtr(_) => CgValue::ListPtr(value),
            CgValue::Instance { class, .. } => CgValue::Instance {
                class: class.clone(),
                pointer: value,
            },
        }
    }

    /// Two values can be merged by a phi only when their runtime layout and
    /// compile-time metadata agree.
    fn phi_compatible(&self, other: &CgValue) -> bool {
        match (self, other) {
            (
                CgValue::IntList {
                    len: left_len,
                    element: left_element,
                    bools: left_bools,
                    ..
                },
                CgValue::IntList {
                    len: right_len,
                    element: right_element,
                    bools: right_bools,
                    ..
                },
            ) => {
                left_len == right_len && left_element == right_element && left_bools == right_bools
            }
            (CgValue::Dict { len: left, .. }, CgValue::Dict { len: right, .. }) => left == right,
            (CgValue::Fn { name: left, .. }, CgValue::Fn { name: right, .. }) => left == right,
            (CgValue::Instance { class: left, .. }, CgValue::Instance { class: right, .. }) => {
                left == right
            }
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

/// A stack slot (alloca in the entry block) for a mutable integer or boolean
/// local. Reads and writes go through the slot so LLVM's mem2reg pass can
/// rebuild SSA at -O2, which correctly handles loop back-edges and branch
/// merges without manually emitted phi nodes.
#[derive(Clone)]
struct IntSlot {
    ptr: String,
    is_bool: bool,
}

#[derive(Default)]
struct Generator {
    next: usize,
    str_globals: Vec<String>,
    /// Source value of every string global, so codegen can read back a
    /// global's bytes (for `ord`) (#197).
    str_values: HashMap<String, String>,
    /// Printed forms of literal int lists and tuples, keyed by the list
    /// pointer temp (#195).
    list_consts: HashMap<String, String>,
    /// Opening delimiter of every list or tuple built by `list`, keyed by the
    /// pointer temp. A tuple is the only shape whose printed form needs a
    /// trailing comma for one element, so the runtime printer only takes the
    /// list path when this is absent or `[`.
    list_open: HashMap<String, char>,
    /// Whether every element of a run-time list is a bool, keyed by the list
    /// pointer. A comprehension over a bool list keeps the bool-ness of its
    /// elements, so the printer can render `True` and `False`.
    list_bools: HashMap<String, bool>,
    /// Run-time lists whose elements are string pointers, keyed by the list
    /// pointer temp. Only `str.split` produces them today.
    strlists: std::collections::HashSet<String>,
    /// Whether a string-list print lowered, which decides whether the repr
    /// helper is emitted at all.
    repr_used: bool,
    /// Opening delimiter and bool-ness of every plain inner list or tuple of
    /// a nested literal, keyed by the outer pointer temp. The printer reads
    /// it back when the outer shape holds its pointers at run time.
    list_inner_open: HashMap<String, Vec<(char, bool)>>,
    /// List buffers carrying a capacity word just below the count slot, keyed
    /// by the pointer temp. Only buffers allocated by `list` get one; every
    /// other producer (sorted, concatenation, slices, comprehensions) does
    /// not, and `append` declines for those.
    capped_ptrs: std::collections::HashSet<String>,
    /// List buffers whose pointer was stored somewhere else (inside another
    /// list, a subscript slot or an instance field). Growing such a buffer
    /// with realloc would leave the stored copy pointing at freed memory, so
    /// `append` declines for them.
    escaped_ptrs: std::collections::HashSet<String>,
    /// Names a method call appends to inside the current function. Their
    /// literal lists are bound through a pointer slot so growth inside a loop
    /// stays reachable; collected afresh per function, and a miss only makes
    /// an append decline.
    append_names: std::collections::HashSet<String>,
    signatures: HashMap<String, Vec<String>>,
    pointer_signatures: HashMap<String, Vec<String>>,
    pointer_returns: HashMap<String, PointerReturn>,
    classes: HashMap<String, ClassInfo>,
    methods: HashMap<(String, String), String>,
    /// Stack slots for mutable integer and boolean locals, keyed by source
    /// name. Allocated once in the entry block of the current function.
    slots: HashMap<String, IntSlot>,
    /// Entry-block allocas collected while emitting the current function,
    /// inserted right after `entry:` by `finish_function`.
    allocas: Vec<String>,
    /// Whether the current function emitted an overflow branch.
    overflow_used: bool,
    /// Whether the current function emitted a division-by-zero branch.
    zerodiv_used: bool,
    /// Active loop targets: (continue_label, break_label).
    loop_stack: Vec<(String, String)>,
    /// Compiled lambda functions waiting to be emitted at module level.
    lambdas: Vec<(String, Vec<String>)>,
    /// Stack of active exception handler labels (for simplified `raise`).
    handler_stack: Vec<String>,
    /// Slot holding the current exception value, so bare `raise` can re-raise it.
    exception_slot: Option<String>,
    /// Slot holding the current heap exception object, so a handler can bind
    /// `except Type as name` and release the object when it finishes.
    exception_object_slot: Option<String>,
    /// Whether a run-time exception object was lowered, which decides whether
    /// the object helpers are emitted at all.
    exception_runtime_used: bool,
    /// Whether a `split` was lowered, which decides whether its run-time
    /// helper is emitted at all.
    split_used: bool,
    /// Nested functions lifted to module level: (synthetic name, function).
    nested_functions: Vec<(String, Function)>,
}

#[derive(Clone, Default)]
struct ClassInfo {
    fields: Vec<FieldInfo>,
}

#[derive(Clone)]
struct FieldInfo {
    name: String,
    is_string: bool,
    instance: Option<String>,
}

type Env = HashMap<String, CgValue>;

impl Generator {
    fn module(&mut self, items: &[Item]) -> String {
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
        // Built-in string methods (linked by `'a'.upper()` and `'a'.lower()`).
        for (case_name, lo, hi, delta) in [
            ("rune_str_upper", 97, 122, 32),
            ("rune_str_lower", 65, 90, -32),
        ] {
            self.signatures
                .insert(case_name.to_string(), vec!["s".to_string()]);
            self.pointer_signatures
                .insert(case_name.to_string(), Vec::new());
            function_lines.extend(self.str_case(case_name, lo, hi, delta));
        }
        // `strip()`, `lstrip()` and `rstrip()` share one run-time helper.
        self.signatures
            .insert("rune_str_strip".to_string(), vec!["s".to_string()]);
        self.pointer_signatures
            .insert("rune_str_strip".to_string(), Vec::new());
        function_lines.extend(self.str_strip());
        // `'ab' * 3` shares one run-time helper.
        self.signatures
            .insert("rune_str_repeat".to_string(), vec!["s".to_string()]);
        self.pointer_signatures
            .insert("rune_str_repeat".to_string(), Vec::new());
        function_lines.extend(self.str_repeat());
        // Built-in `open()` returns a file object (`rune_file` instance with
        // `__enter__`/`__exit__`). `__exit__` is a no-op: the file is closed
        // when the process exits.
        let file_class = crate::ast::Class {
            name: "rune_file".to_string(),
            bases: Vec::new(),
            attributes: Vec::new(),
            methods: vec![
                crate::ast::Function {
                    name: "__enter__".to_string(),
                    parameters: Vec::new(),
                    defaults: Vec::new(),
                    keyword_only: Vec::new(),
                    vararg: None,
                    kwarg: None,
                    string_parameters: Vec::new(),
                    list_parameters: Vec::new(),
                    instance_parameters: vec![("self".to_string(), "rune_file".to_string())],
                    body: vec![crate::ast::Stmt::Return(crate::ast::Expr::Name(
                        "self".to_string(),
                    ))],
                },
                crate::ast::Function {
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
        let mut lines = vec![
            "@rune_fmt = private constant [6 x i8] c\"%lld\\0A\\00\"".to_string(),
            "@rune_fmt_raw = private constant [5 x i8] c\"%lld\\00\"".to_string(),
            "@rune_str_fmt = private constant [4 x i8] c\"%s\\0A\\00\"".to_string(),
            "@rune_str_raw = private constant [3 x i8] c\"%s\\00\"".to_string(),
            "declare i32 @printf(ptr, ...)".to_string(),
            "declare i32 @putchar(i32)".to_string(),
            "declare i32 @snprintf(ptr, i64, ptr, ...)".to_string(),
            "declare ptr @malloc(i64)".to_string(),
            "declare ptr @strcat(ptr, ptr)".to_string(),
            "declare i64 @strlen(ptr)".to_string(),
            "declare i32 @strcmp(ptr, ptr)".to_string(),
            "declare i32 @strncmp(ptr, ptr, i64)".to_string(),
            "declare ptr @strstr(ptr, ptr)".to_string(),
            "declare ptr @strcpy(ptr, ptr)".to_string(),
            "declare void @memcpy(ptr, ptr, i64)".to_string(),
            "declare ptr @realloc(ptr, i64)".to_string(),
            "declare void @exit(i32)".to_string(),
            "@rune_file_mode_r = private constant [2 x i8] c\"r\\00\"".to_string(),
            "declare ptr @fopen(ptr, ptr)".to_string(),
        ];
        if cfg!(windows) {
            // The Windows CRT opens the output streams in text mode and
            // rewrites LF into CRLF; main switches both descriptors to
            // binary mode through _setmode so the compiled program emits
            // the same bytes as the interpreter fallback on every host.
            lines.push("declare i32 @_setmode(i32, i32)".to_string());
        }
        let mut output = self.str_globals.clone();
        output.extend(lines);
        output.extend(function_lines);
        output.extend(main_lines);
        // The exception object helpers are emitted only when a raise needed
        // one, so a program without them carries no dead code.
        if self.exception_runtime_used {
            output.extend(self.exception_runtime());
        }
        if self.split_used {
            output.extend(self.str_split_runtime());
        }
        if self.repr_used {
            output.extend(self.str_repr());
        }
        output.join("\n") + "\n"
    }

    fn function(&mut self, function: &Function) -> Vec<String> {
        self.append_names = Self::collect_append_names(&function.body);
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
        self.begin_exception_slots(&mut lines);
        let mut env = Env::new();
        self.slots.clear();
        self.allocas.clear();
        for parameter in &function.parameters {
            let value = format!("%{}", sanitize(parameter));
            let instance = function
                .instance_parameters
                .iter()
                .find(|(name, class)| name == parameter && self.classes.contains_key(class));
            if function.string_parameters.contains(parameter) {
                env.insert(parameter.clone(), CgValue::StrPtr(value));
            } else if function.list_parameters.contains(parameter) {
                env.insert(parameter.clone(), CgValue::ListPtr(value));
            } else if let Some((_, class)) = instance {
                env.insert(
                    parameter.clone(),
                    CgValue::Instance {
                        class: class.clone(),
                        pointer: value,
                    },
                );
            } else {
                self.store_int(parameter, &mut lines, &value, false);
            }
        }
        let exit = self.block("exit");
        self.overflow_used = false;
        let terminated = self.statements(&mut lines, &function.body, &mut env, &exit);
        self.finish_function(lines, terminated, &exit)
    }

    /// Emits the built-in `math.floor` function: `floor(i64)` is the identity.
    fn math_floor(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let exit = self.block("exit");
        let mut lines = vec![
            "define i64 @rune_math_floor(i64 %x) {".to_string(),
            "entry:".to_string(),
            "%retval = alloca i64".to_string(),
            "store i64 0, ptr %retval".to_string(),
        ];
        self.begin_exception_slots(&mut lines);
        // floor(x) == x for integers: store the argument into the result slot,
        // then branch to exit.
        lines.push("store i64 %x, ptr %retval".to_string());
        lines.push(format!("br label %{exit}"));
        self.close_function(&mut lines, false, &exit);
        lines
    }

    /// Emits a built-in string case-conversion method (`rune_str_upper` or
    /// `rune_str_lower`): copies the input string to a freshly allocated
    /// buffer and converts ASCII letters in `[lo, hi]` by `delta` in place.
    /// The shift is emitted as `sub i8`, so `delta` is negative to raise
    /// letters (`lower`).
    fn str_case(&mut self, name: &str, lo: i32, hi: i32, delta: i32) -> Vec<String> {
        self.overflow_used = false;
        let exit = self.block("exit");
        let done = self.block("done");
        let loop_lbl = self.block("loop");
        let body = self.block("body");
        let mut lines = vec![
            format!("define ptr @{name}(ptr %s) {{"),
            "entry:".to_string(),
            "%retval = alloca ptr".to_string(),
            "store ptr null, ptr %retval".to_string(),
        ];
        self.begin_exception_slots(&mut lines);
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
        // %lo_bound = icmp sge i8 %char, lo
        let lo_bound = self.temp("lo_bound");
        lines.push(format!("%{lo_bound} = icmp sge i8 %{char_v}, {lo}"));
        // %hi_bound = icmp sle i8 %char, hi
        let hi_bound = self.temp("hi_bound");
        lines.push(format!("%{hi_bound} = icmp sle i8 %{char_v}, {hi}"));
        // %should_conv = and i1 %lo_bound, %hi_bound
        let should_conv = self.temp("should_conv");
        lines.push(format!("%{should_conv} = and i1 %{lo_bound}, %{hi_bound}"));
        // %shifted = sub i8 %char_v, delta
        let shifted = self.temp("shifted");
        lines.push(format!("%{shifted} = sub i8 %{char_v}, {delta}"));
        // %new_char = select i1 %should_conv, i8 %shifted, i8 %char_v
        let new_char = self.temp("new_char");
        lines.push(format!(
            "%{new_char} = select i1 %{should_conv}, i8 %{shifted}, i8 %{char_v}"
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
    fn file_open(&mut self) -> Vec<String> {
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

    fn main(&mut self, body: &[Stmt]) -> Vec<String> {
        self.append_names = Self::collect_append_names(body);
        let mut lines = vec![
            "define i64 @main() {".to_string(),
            "entry:".to_string(),
            "%retval = alloca i64".to_string(),
            "store i64 0, ptr %retval".to_string(),
        ];
        if cfg!(windows) {
            // _O_BINARY (0x8000) on descriptor 1 (stdout) and 2 (stderr):
            // the text-mode CRT would otherwise turn every LF into CRLF,
            // breaking byte parity with the interpreter fallback.
            lines.push("call i32 @_setmode(i32 1, i32 32768)".to_string());
            lines.push("call i32 @_setmode(i32 2, i32 32768)".to_string());
        }
        // Slot pour l'exception courante, utilisé par `raise` et bare `raise`.
        self.begin_exception_slots(&mut lines);
        let exit = self.block("exit");
        self.slots.clear();
        self.allocas.clear();
        self.overflow_used = false;
        let terminated = self.statements(&mut lines, body, &mut Env::new(), &exit);
        self.finish_function(lines, terminated, &exit)
    }

    /// Appends the shared overflow block of the current function. Integer
    /// arithmetic overflows i64, while CPython integers are unbounded, so
    /// the compiled path stops with a documented error instead of a wrong
    /// wrapped result.
    fn overflow_block(&mut self, lines: &mut Vec<String>) {
        if !self.overflow_used {
            return;
        }
        let message = self.string_global("OverflowError: integer overflow\n");
        lines.push("overflow:".to_string());
        lines.push(format!("call i32 (ptr, ...) @printf(ptr @{message})"));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
    }

    /// Appends the shared division-by-zero block of the current function.
    /// Integer division and modulo by zero raise ZeroDivisionError in
    /// CPython; an unchecked `sdiv`/`srem` would instead yield a poison
    /// value, so the compiled path stops with the documented error.
    fn zerodiv_block(&mut self, lines: &mut Vec<String>) {
        if !self.zerodiv_used {
            return;
        }
        let message = self.string_global("ZeroDivisionError: division by zero\n");
        lines.push("zerodiv:".to_string());
        lines.push(format!("call i32 (ptr, ...) @printf(ptr @{message})"));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
    }

    fn close_function(&mut self, lines: &mut Vec<String>, terminated: bool, exit: &str) {
        if !terminated {
            lines.push(format!("br label %{exit}"));
        }
        lines.push(format!("{exit}:"));
        let value = self.temp("result");
        lines.push(format!("%{value} = load i64, ptr %retval"));
        lines.push(format!("ret i64 %{value}"));
        self.overflow_block(lines);
        self.zerodiv_block(lines);
        lines.push("}".to_string());
    }

    /// Returns the entry-block stack slot of an integer or boolean local,
    /// allocating it on first use.
    fn int_slot(&mut self, name: &str, is_bool: bool) -> String {
        if let Some(slot) = self.slots.get(name) {
            if slot.is_bool != is_bool {
                panic!("variable changes between int and bool in codegen");
            }
            return slot.ptr.clone();
        }
        let ptr = self.temp("var");
        self.allocas.push(format!("%{ptr} = alloca i64"));
        self.slots.insert(
            name.to_string(),
            IntSlot {
                ptr: ptr.clone(),
                is_bool,
            },
        );
        ptr
    }

    /// Stores an i64 value into the stack slot of an integer or boolean local.
    fn store_int(&mut self, name: &str, lines: &mut Vec<String>, value: &str, is_bool: bool) {
        let ptr = self.int_slot(name, is_bool);
        lines.push(format!("store i64 {value}, ptr %{ptr}"));
    }

    /// Emits the function epilogue: inserts entry-block allocas, then closes
    /// with the shared `overflow_block`.
    fn finish_function(
        &mut self,
        mut lines: Vec<String>,
        terminated: bool,
        exit: &str,
    ) -> Vec<String> {
        let allocas = std::mem::take(&mut self.allocas);
        lines.splice(2..2, allocas);
        self.close_function(&mut lines, terminated, exit);
        lines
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
                Stmt::FunctionDef(function) => {
                    // Lift the nested function to module level and bind its
                    // original name to the synthetic function value so calls
                    // resolve to it.
                    let synth_name = format!("rune_nested_{}", self.next);
                    self.next += 1;
                    self.nested_functions
                        .push((synth_name.clone(), function.clone()));
                    // Register the signature so `call` can resolve the
                    // synthetic symbol while codegen of the enclosing function
                    // is still in progress (the function is emitted later in
                    // `module`).
                    self.signatures
                        .insert(synth_name.clone(), function.parameters.clone());
                    env.insert(
                        function.name.clone(),
                        CgValue::Fn {
                            name: synth_name.clone(),
                            pointer: synth_name,
                        },
                    );
                }
                Stmt::Return(expr) => {
                    let value = self.expression(lines, expr, env);
                    let value = self.as_i64(lines, value);
                    lines.push(format!("store i64 {value}, ptr %retval"));
                    lines.push(format!("br label %{exit}"));
                    return true;
                }
                Stmt::Expr(expr) => {
                    self.expression(lines, expr, env);
                }
                Stmt::Assign { name, value } => {
                    let value = self.expression(lines, value, env);
                    if matches!(value, CgValue::Int(_) | CgValue::Bool(_)) {
                        let is_bool = matches!(value, CgValue::Bool(_));
                        self.store_int(name, lines, &value.as_int(), is_bool);
                        env.remove(name);
                    } else if self.append_names.contains(name) {
                        // A variable append may grow inside a loop: bind it
                        // through a pointer slot allocated here, so every use
                        // reloads the current buffer and a realloc cannot
                        // strand an SSA pointer defined outside the loop.
                        if let CgValue::IntList {
                            ptr,
                            element: None,
                            bools,
                            ..
                        } = &value
                        {
                            if self.capped_ptrs.contains(ptr) {
                                let slot = self.temp("lslot");
                                lines.push(format!("%{slot} = alloca ptr"));
                                lines.push(format!("store ptr %{ptr}, ptr %{slot}"));
                                self.slots.remove(name);
                                let empty = matches!(&value, CgValue::IntList { len: 0, .. });
                                env.insert(
                                    name.clone(),
                                    CgValue::ListSlot {
                                        slot: format!("%{slot}"),
                                        buffer_key: ptr.clone(),
                                        bools: *bools,
                                        empty,
                                    },
                                );
                            } else {
                                self.slots.remove(name);
                                env.insert(name.clone(), value);
                            }
                        } else {
                            self.slots.remove(name);
                            env.insert(name.clone(), value);
                        }
                    } else {
                        self.slots.remove(name);
                        env.insert(name.clone(), value);
                    }
                }
                Stmt::SetSubscript {
                    object,
                    index,
                    value,
                } => {
                    let value = self.expression(lines, value, env);
                    self.set_slot(lines, object, index, value, env);
                }
                Stmt::AugAssign { name, op, value } => {
                    let left = self.expression(lines, &crate::ast::Expr::Name(name.clone()), env);
                    let right = self.expression(lines, value, env);
                    let left_i = self.as_i64(lines, left);
                    let right_i = self.as_i64(lines, right);
                    let temp = self.temp("aug");
                    let result = self.arith(lines, *op, &left_i, &right_i, &temp);
                    // `arith` yields an integer; store it back into the slot.
                    self.store_int(name, lines, &result.as_int(), false);
                }
                Stmt::AssignTargets { targets, value } => {
                    let source = value;
                    let value = self.expression(lines, source, env);
                    for target in targets {
                        match target {
                            Expr::Name(name) => {
                                if matches!(value, CgValue::Int(_) | CgValue::Bool(_)) {
                                    let is_bool = matches!(value, CgValue::Bool(_));
                                    self.store_int(name, lines, &value.as_int(), is_bool);
                                    env.remove(name);
                                } else {
                                    self.slots.remove(name);
                                    env.insert(name.clone(), value.clone());
                                }
                            }
                            Expr::Subscript {
                                value: object,
                                index,
                            } => {
                                let Expr::Name(object) = &**object else {
                                    panic!("subscript target needs a name in codegen");
                                };
                                self.set_slot(lines, object, index, value.clone(), env);
                            }
                            Expr::Tuple(items) => {
                                self.unpack_tuple(lines, &value, source, items, env);
                            }
                            _ => panic!("this assignment target is not compiled"),
                        }
                    }
                }
                Stmt::AugAssignTarget { target, op, value } => {
                    let Expr::Subscript {
                        value: object,
                        index,
                    } = target
                    else {
                        panic!("this augmented target is not compiled");
                    };
                    let Expr::Name(object) = &**object else {
                        panic!("augmented subscript target needs a name in codegen");
                    };
                    let read = Expr::Subscript {
                        value: Box::new(Expr::Name(object.clone())),
                        index: index.clone(),
                    };
                    let left = self.expression(lines, &read, env).as_int();
                    let right = self.expression(lines, value, env).as_int();
                    let temp = self.temp("augtarget");
                    let result = self.arith(lines, *op, &left, &right, &temp);
                    self.set_slot(lines, object, index, result, env);
                }
                Stmt::SetAttribute {
                    object,
                    name,
                    value,
                } => {
                    let value = self.expression(lines, value, env);
                    // A list stored in a field escapes: growing it later must
                    // not move it under the field's stored pointer.
                    match &value {
                        CgValue::IntList { ptr, .. } => {
                            self.escaped_ptrs.insert(ptr.clone());
                        }
                        CgValue::ListPtr(pointer) => {
                            self.escaped_ptrs
                                .insert(pointer.trim_start_matches('%').to_string());
                        }
                        CgValue::ListSlot { buffer_key, .. } => {
                            self.escaped_ptrs.insert(buffer_key.clone());
                        }
                        _ => {}
                    }
                    self.set_attribute(lines, object, name, value, env);
                }
                Stmt::Pass => {}
                Stmt::Break => {
                    let target = self.loop_stack.last().map(|(_, b)| b.clone());
                    if let Some(label) = target {
                        lines.push(format!("br label %{label}"));
                    } else {
                        panic!("break outside loop is not compiled");
                    }
                    return true;
                }
                Stmt::Continue => {
                    let target = self.loop_stack.last().map(|(c, _)| c.clone());
                    if let Some(label) = target {
                        lines.push(format!("br label %{label}"));
                    } else {
                        panic!("continue outside loop is not compiled");
                    }
                    return true;
                }
                Stmt::Del(name) => {
                    if env.remove(name).is_none() && self.slots.remove(name).is_none() {
                        panic!("del of an undefined name is not compiled");
                    }
                }
                Stmt::Global(_) | Stmt::Nonlocal(_) => {
                    // Scope declarations only: no codegen needed, the flat env
                    // already treats every name as module-level.
                }
                Stmt::Assert { condition, message } => {
                    let value = self.expression(lines, condition, env);
                    let test = self.truth_test(lines, value);
                    let ok = self.block("assert_ok");
                    let fail = self.block("assert_fail");
                    lines.push(format!("br i1 %{test}, label %{ok}, label %{fail}"));
                    lines.push(format!("{fail}:"));
                    if let Some(msg) = message {
                        let msg_value = self.expression(lines, msg, env);
                        match msg_value {
                            CgValue::Str(global) => {
                                let ptr = self.temp("str");
                                let len = self.string_len(&global);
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
                            _ => {
                                let fallback = self.string_global("AssertionError\n");
                                lines.push(format!("call i32 (ptr, ...) @printf(ptr @{fallback})"));
                            }
                        }
                    } else {
                        let default = self.string_global("AssertionError\n");
                        lines.push(format!("call i32 (ptr, ...) @printf(ptr @{default})"));
                    }
                    lines.push("call void @exit(i32 1)".to_string());
                    lines.push("unreachable".to_string());
                    lines.push(format!("{ok}:"));
                }
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    // Simplified try: at most one catch-all bare `except:`,
                    // optional `else`, optional `finally`. Exceptions raised by
                    // called functions are not caught (no LLVM landingpads),
                    // only explicit raise statements inside the try body are.
                    let handler = handlers.first();
                    let has_handler = handler.is_some();
                    let has_finally = !finally_body.is_empty();
                    let has_else = !else_body.is_empty();
                    // try/except/finally (handler + finally) is not yet
                    // compiled: exception propagation through finally needs
                    // more infrastructure.
                    if has_handler && has_finally {
                        return true;
                    }
                    let try_label = self.block("try_body");
                    let after_handler = self.block("try_after");
                    if has_handler {
                        // try/except with optional else.
                        let handler_label = self.block("try_handler");
                        let handler = handler.unwrap();
                        let else_label = if has_else {
                            Some(self.block("try_else"))
                        } else {
                            None
                        };
                        let body_target = else_label.as_ref().map_or(&after_handler, |l| l);
                        self.handler_stack.push(handler_label.clone());
                        lines.push(format!("br label %{}", try_label));
                        lines.push(format!("{}:", try_label));
                        let mut body_env = env.clone();
                        let body_terminated =
                            self.statements(lines, body, &mut body_env, body_target);
                        let body_pred = self.close_branch(lines, body_target, body_terminated);
                        self.handler_stack.pop();
                        lines.push(format!("{}:", handler_label));
                        let mut handler_env = body_env.clone();
                        // `except Type as name` binds the heap object when the
                        // body only raises that exact type, because the
                        // compiled handler runs for every raise in the body.
                        let binding = handler
                            .name
                            .as_ref()
                            .zip(handler.exception.as_ref())
                            .and_then(|(name, exception)| {
                                let Expr::Name(type_name) = exception else {
                                    return None;
                                };
                                for statement in body {
                                    if let Stmt::Raise(Some(expr), _) = statement {
                                        let (raised, _) = Self::raised_exception(expr)?;
                                        if &raised != type_name {
                                            return None;
                                        }
                                    }
                                }
                                Some(name.clone())
                            });
                        if let Some(name) = &binding {
                            if let Some(slot) = self.exception_object_slot.clone() {
                                let pointer = self.temp("exc_bound");
                                lines.push(format!("%{pointer} = load ptr, ptr {slot}"));
                                handler_env.insert(
                                    name.clone(),
                                    CgValue::Exception {
                                        pointer: format!("%{pointer}"),
                                    },
                                );
                            }
                        }
                        let handler_terminated =
                            self.statements(lines, &handler.body, &mut handler_env, &after_handler);
                        if binding.is_some() && !handler_terminated {
                            // The handler owned the object; releasing it here
                            // is the first `free` the compiled path emits.
                            if let Some(slot) = self.exception_object_slot.clone() {
                                lines.push(format!("call void @rune_exc_free(ptr {slot})"));
                                lines.push(format!("store ptr null, ptr {slot}"));
                            }
                        }
                        let handler_pred =
                            self.close_branch(lines, &after_handler, handler_terminated);
                        if has_else {
                            let else_label = else_label.unwrap();
                            lines.push(format!("{}:", else_label));
                            let mut else_env = body_env.clone();
                            let else_terminated =
                                self.statements(lines, else_body, &mut else_env, &after_handler);
                            let else_pred =
                                self.close_branch(lines, &after_handler, else_terminated);
                            let (body_side_env, body_side_block): (&Env, Option<String>) =
                                match &else_pred {
                                    Some(ep) => (&else_env, Some(ep.clone())),
                                    None => match &body_pred {
                                        Some(bp) => (&body_env, Some(bp.clone())),
                                        None => (&body_env, None),
                                    },
                                };
                            lines.push(format!("{}:", after_handler));
                            match (body_side_block, handler_pred) {
                                (Some(left_block), Some(right_block)) => {
                                    *env = self.merge_envs(
                                        lines,
                                        body_side_env,
                                        &left_block,
                                        &handler_env,
                                        &right_block,
                                    );
                                }
                                (Some(_), None) => *env = body_side_env.clone(),
                                (None, Some(_)) => *env = handler_env.clone(),
                                (None, None) => {}
                            }
                        } else {
                            lines.push(format!("{}:", after_handler));
                            match (body_pred, handler_pred) {
                                (Some(body_block), Some(handler_block)) => {
                                    *env = self.merge_envs(
                                        lines,
                                        &body_env,
                                        &body_block,
                                        &handler_env,
                                        &handler_block,
                                    );
                                }
                                (Some(_), None) => *env = body_env,
                                (None, Some(_)) => *env = handler_env,
                                (None, None) => {}
                            }
                        }
                    } else if has_finally {
                        // try/finally without except: finally always runs after
                        // the try body. The flow is linear (body -> finally ->
                        // after_handler), so no phi-node merge is needed.
                        // Exception propagation through finally is not yet
                        // supported; a raise inside the try body goes to
                        // unhandled.
                        let finally_label = self.block("try_finally");
                        lines.push(format!("br label %{}", try_label));
                        lines.push(format!("{}:", try_label));
                        let mut body_env = env.clone();
                        let body_terminated =
                            self.statements(lines, body, &mut body_env, &finally_label);
                        if !body_terminated {
                            lines.push(format!("br label %{}", finally_label));
                        }
                        lines.push(format!("{}:", finally_label));
                        let mut finally_env = body_env.clone();
                        let finally_terminated =
                            self.statements(lines, finally_body, &mut finally_env, &after_handler);
                        if !finally_terminated {
                            lines.push(format!("br label %{}", after_handler));
                        }
                        lines.push(format!("{}:", after_handler));
                        if body_terminated {
                            *env = body_env;
                        } else {
                            *env = finally_env;
                        }
                    } else {
                        panic!("try without handler or finally is not compiled");
                    }
                }
                Stmt::Raise(Some(expr), _) => {
                    // A raise with no handler in this function has no native
                    // rendering: CPython prints a traceback with the file, the
                    // line and the source text, and the compiled path carries
                    // none of those yet. Decline so the interpreter renders the
                    // real traceback instead of a message that is not Python's.
                    let Some(handler_label) = self.handler_stack.last().cloned() else {
                        panic!("an unhandled raise is not compiled");
                    };
                    // A builtin exception built from one string becomes a heap
                    // object, so an `except Type as name` handler can bind it.
                    if let Some((type_name, message)) = Self::raised_exception(expr) {
                        let type_global = self.string_global(&type_name);
                        let message_global = self.string_global(&message);
                        let type_ptr = self.text_pointer(lines, &type_global);
                        let message_ptr = self.text_pointer(lines, &message_global);
                        let object = self.temp("exc_raise");
                        lines.push(format!(
                            "%{object} = call ptr @rune_exc_new(ptr {type_ptr}, ptr {message_ptr})"
                        ));
                        if let Some(slot) = &self.exception_object_slot {
                            lines.push(format!("store ptr %{object}, ptr {slot}"));
                        }
                        self.exception_runtime_used = true;
                        lines.push(format!("br label %{}", handler_label));
                        return true;
                    }
                    let value = self.expression(lines, expr, env);
                    let value_i = self.as_i64(lines, value);
                    if let Some(slot) = &self.exception_slot {
                        lines.push(format!("store i64 {}, ptr {}", value_i, slot));
                    }
                    lines.push(format!("br label %{}", handler_label));
                    return true;
                }
                Stmt::Raise(None, _) => {
                    // Bare `raise`: recharger l'exception courante depuis le slot
                    // et la propager au handler enclosant. Sans handler, la source
                    // decline comme un `raise` non gere: le traceback de CPython
                    // ne peut pas etre reproduit ici.
                    let Some(handler_label) = self.handler_stack.last().cloned() else {
                        panic!("an unhandled raise is not compiled");
                    };
                    if let Some(slot) = self.exception_slot.clone() {
                        let exc_val = self.temp("exc_val");
                        lines.push(format!("%{} = load i64, ptr {}", exc_val, slot));
                        lines.push(format!("br label %{}", handler_label));
                    } else {
                        panic!("bare raise without exception slot");
                    }
                    return true;
                }
                Stmt::With { items, body } => {
                    // `with expr as name:` evaluates `expr` (an instance), binds
                    // `name` to the result of `__enter__`, runs the body, then
                    // calls `__exit__`. Only a single context manager item is
                    // supported; `__enter__`/`__exit__` are called when they
                    // exist on the instance's class.
                    if items.len() != 1 {
                        panic!("with multiple context managers is not compiled");
                    }
                    let (context_expr, as_name) = &items[0];
                    let context_value = self.expression(lines, context_expr, env);
                    let CgValue::Instance { class, pointer } = context_value else {
                        panic!("with context manager must be an instance");
                    };
                    let exit_label = self.block("with_exit");
                    let after_body = self.block("with_after_body");
                    // Call __enter__ and bind `as` to its result.
                    let enter_method = self
                        .methods
                        .get(&(class.clone(), "__enter__".to_string()))
                        .cloned();
                    if let Some(enter_method) = enter_method {
                        let enter_values = vec![CgValue::Instance {
                            class: class.clone(),
                            pointer: pointer.clone(),
                        }];
                        let enter_arguments =
                            self.call_arguments(lines, &enter_method, enter_values);
                        let enter_call = self.temp("call");
                        lines.push(format!(
                            "%{enter_call} = call i64 @rune_{}({})",
                            sanitize(&enter_method),
                            enter_arguments.join(", ")
                        ));
                        if let Some(name) = as_name {
                            env.insert(name.clone(), CgValue::Int(format!("%{enter_call}")));
                        }
                    } else if let Some(name) = as_name {
                        env.insert(
                            name.clone(),
                            CgValue::Instance {
                                class: class.clone(),
                                pointer: pointer.clone(),
                            },
                        );
                    }
                    // Run the body, jumping to after_body when it falls through.
                    let terminated = self.statements(lines, body, env, &after_body);
                    if !terminated {
                        lines.push(format!("br label %{after_body}"));
                    }
                    // Call __exit__(self, etype, value, traceback), then continue
                    // to the exit label. When no exception is active, etype,
                    // value and traceback are all 0 (None).
                    lines.push(format!("{}:", after_body));
                    let exit_method = self
                        .methods
                        .get(&(class.clone(), "__exit__".to_string()))
                        .cloned();
                    if let Some(exit_method) = exit_method {
                        let exit_values = vec![
                            CgValue::Instance {
                                class: class.clone(),
                                pointer: pointer.clone(),
                            },
                            CgValue::Int("0".to_string()),
                            CgValue::Int("0".to_string()),
                            CgValue::Int("0".to_string()),
                        ];
                        let exit_arguments = self.call_arguments(lines, &exit_method, exit_values);
                        let exit_call = self.temp("call");
                        lines.push(format!(
                            "%{exit_call} = call i64 @rune_{}({})",
                            sanitize(&exit_method),
                            exit_arguments.join(", ")
                        ));
                    }
                    if !terminated {
                        lines.push(format!("br label %{exit_label}"));
                    }
                    lines.push(format!("{}:", exit_label));
                }
                Stmt::Import { module, .. } => {
                    // `import math` is accepted as a no-op (the module is
                    // linked natively when its functions are used).
                    if module != "math" {
                        panic!("import of {module} is not compiled");
                    }
                }
                Stmt::FromImport { module, names, .. } => {
                    // `from math import name` binds each known math function
                    // to a synthetic function that will be defined at module
                    // level. Unknown names or other modules need the
                    // interpreter.
                    if module != "math" {
                        panic!("from import of {module} is not compiled");
                    }
                    for (name, alias) in names {
                        let bind_name = alias.as_ref().unwrap_or(name);
                        let synth_name = format!("math_{name}");
                        env.insert(
                            bind_name.clone(),
                            CgValue::Fn {
                                name: synth_name.clone(),
                                pointer: synth_name,
                            },
                        );
                    }
                }
                Stmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let value = self.expression(lines, condition, env);
                    let test = self.truth_test(lines, value);
                    let then_label = self.block("then");
                    let else_label = self.block("else");
                    let merge_label = self.block("merge");
                    lines.push(format!(
                        "br i1 %{test}, label %{then_label}, label %{else_label}"
                    ));
                    let (then_env, then_pred) =
                        self.branch(lines, then_body, env, &then_label, &merge_label, exit);
                    let (else_env, else_pred) =
                        self.branch(lines, else_body, env, &else_label, &merge_label, exit);
                    lines.push(format!("{merge_label}:"));
                    match (then_pred, else_pred) {
                        (Some(then), Some(else_)) => {
                            *env = self.merge_envs(lines, &then_env, &then, &else_env, &else_);
                        }
                        (Some(_), None) => *env = then_env,
                        (None, Some(_)) => *env = else_env,
                        (None, None) => {}
                    }
                }
                Stmt::For {
                    target,
                    iterable,
                    body,
                    ..
                } => {
                    self.for_loop(lines, target, iterable, body, env, exit);
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    self.while_loop(lines, condition, body, env, exit);
                }
            }
        }
        false
    }

    fn for_loop(
        &mut self,
        lines: &mut Vec<String>,
        target: &str,
        iterable: &Expr,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        // `for i in range(...)` lowers to a counter loop; the range call is
        // never evaluated as a value, and a user-defined `range` keeps the
        // list path.
        if let Expr::Call { name, args } = iterable {
            if name == "range" && !self.signatures.contains_key("range") {
                self.for_range(lines, target, args, body, env, exit);
                return;
            }
        }
        // `for target in d.items()` and `for target in d.values()` walk the
        // dict's pairs directly. The view is never a value of its own here, so
        // the loop reads the flat array instead of building a list.
        if let Expr::MethodCall { object, name, args } = iterable {
            if matches!(name.as_str(), "items" | "values") && args.is_empty() {
                let evaluated = self.expression(lines, object, env);
                if let CgValue::Dict { ptr, .. } = evaluated {
                    self.for_dict_view(
                        lines,
                        target,
                        &format!("%{ptr}"),
                        name == "values",
                        body,
                        env,
                        exit,
                    );
                    return;
                }
                panic!("dict views need a dict");
            }
        }
        // `for a, b in zip(xs, ys)` walks both lists together; the zip call is
        // never materialized as a value here.
        if let Expr::Call { name, args } = iterable {
            if name == "zip" && !self.signatures.contains_key("zip") {
                self.for_zip(lines, target, args, body, env, exit);
                return;
            }
        }
        let iterable_val = self.expression(lines, iterable, env);
        // String iteration: each character becomes a freshly allocated
        // one-byte string bound to the target (#220).
        if matches!(iterable_val, CgValue::Str(_) | CgValue::StrPtr(_)) {
            self.for_string(lines, target, &iterable_val, body, env, exit);
            return;
        }
        // A uniform nested list is tagged by fn list; multi-target loops and
        // single targets need the tag to tell pointer slots from int slots
        // (#240).
        let nested_tagged = matches!(
            &iterable_val,
            CgValue::IntList { element: Some(tag), .. } if tag == "list"
        );
        if matches!(
            &iterable_val,
            CgValue::IntList { element: Some(tag), .. } if tag == "zipped"
        ) {
            panic!("iterating a materialized zip declines");
        }
        // Iterating a dict walks its keys, which is what CPython does; the
        // keys sit one slot apart in pairs, so the walk uses a stride of two
        // where a list uses one. The count lives at index 0 either way.
        let (base_ptr, len, stride) = match iterable_val {
            CgValue::ListSlot { slot, .. } => {
                let buffer = self.slot_buffer(lines, &slot);
                (format!("%{buffer}"), 0, 1usize)
            }
            CgValue::IntList { ptr, len, .. } => (format!("%{ptr}"), len, 1usize),
            CgValue::Dict { ptr, .. } => (format!("%{ptr}"), 0, 2usize),
            CgValue::ListPtr(pointer) => {
                let len_reg = self.temp("len");
                lines.push(format!("%{len_reg} = load i64, ptr {pointer}"));
                (pointer, 0, 1) // len will be loaded dynamically
            }
            _ => panic!("for loop iterable must be a list or a dict"),
        };

        let index_reg = self.temp("idx");
        lines.push(format!("%{index_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index_reg}"));

        let check_label = self.block("for_check");
        let body_label = self.block("for_body");
        let cont_label = self.block("for_cont");
        let done_label = self.block("for_done");

        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{check_label}:"));

        let current_idx = self.temp("cur_idx");
        lines.push(format!("%{current_idx} = load i64, ptr %{index_reg}"));

        let limit = if len > 0 {
            len.to_string()
        } else {
            let limit_reg = self.temp("limit");
            lines.push(format!("%{limit_reg} = load i64, ptr {base_ptr}"));
            format!("%{limit_reg}")
        };

        let cond = self.temp("cond");
        lines.push(format!("%{cond} = icmp slt i64 %{current_idx}, {limit}"));
        lines.push(format!(
            "br i1 %{cond}, label %{body_label}, label %{done_label}"
        ));

        lines.push(format!("{body_label}:"));

        let elem_ptr = self.temp("elem_ptr");
        let offset = self.temp("offset");
        if stride == 1 {
            lines.push(format!("%{offset} = add i64 %{current_idx}, 1"));
        } else {
            let scaled = self.temp("offset_scaled");
            lines.push(format!("%{scaled} = mul i64 %{current_idx}, {stride}"));
            lines.push(format!("%{offset} = add i64 %{scaled}, 1"));
        }
        lines.push(format!(
            "%{elem_ptr} = getelementptr inbounds i64, ptr {base_ptr}, i64 %{offset}"
        ));
        let elem_val = self.temp("elem_val");
        lines.push(format!("%{elem_val} = load i64, ptr %{elem_ptr}"));

        if target.contains(',') {
            // Multi-target loops unpack nested lists; an int element would
            // be inttoptr-ed into a pointer read, so the nested tag is
            // required (#240).
            if !nested_tagged {
                panic!("multi-target loops require nested lists");
            }
            bind_targets(lines, env, target, &elem_val);
        } else if nested_tagged {
            // A single target over a nested list binds the list view instead
            // of the raw pointer bits (#240).
            let inner = self.temp("loop_inner");
            lines.push(format!("%{inner} = inttoptr i64 %{elem_val} to ptr"));
            env.insert(target.to_string(), CgValue::ListPtr(format!("%{inner}")));
        } else {
            self.store_int(target, lines, &format!("%{elem_val}"), false);
            env.remove(target);
        }

        self.loop_stack
            .push((cont_label.clone(), done_label.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{cont_label}"));
        }

        lines.push(format!("{cont_label}:"));
        let next_idx = self.temp("next_idx");
        let cur2 = self.temp("cur_idx2");
        lines.push(format!("%{cur2} = load i64, ptr %{index_reg}"));
        lines.push(format!("%{next_idx} = add i64 %{cur2}, 1"));
        lines.push(format!("store i64 %{next_idx}, ptr %{index_reg}"));
        lines.push(format!("br label %{check_label}"));

        lines.push(format!("{done_label}:"));
        for name in target.split(',') {
            env.remove(name.trim());
        }
    }

    /// Lowers `for target in d.items()` and `for target in d.values()`.
    ///
    /// The counter walks the entries and each slot holds a key followed by its
    /// value, so the key sits at `2i + 1` and the value at `2i + 2`. A two
    /// target loop needs `items`; `values` binds the single target to the value.
    fn for_dict_view(
        &mut self,
        lines: &mut Vec<String>,
        target: &str,
        ptr: &str,
        values_only: bool,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        let names: Vec<String> = target.split(',').map(|n| n.trim().to_string()).collect();
        if values_only && names.len() != 1 {
            panic!("a values loop takes one target");
        }
        if !values_only && names.len() != 2 {
            panic!("an items loop takes two targets");
        }
        let count = self.temp("dv_count");
        lines.push(format!("%{count} = load i64, ptr {ptr}"));
        let index_reg = self.temp("dv_index");
        lines.push(format!("%{index_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index_reg}"));
        let check_label = self.block("dv_check");
        let body_label = self.block("dv_body");
        let cont_label = self.block("dv_cont");
        let done_label = self.block("dv_done");
        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{check_label}:"));
        let current_idx = self.temp("dv_counter");
        lines.push(format!("%{current_idx} = load i64, ptr %{index_reg}"));
        let cond = self.temp("dv_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{current_idx}, %{count}"));
        lines.push(format!(
            "br i1 %{cond}, label %{body_label}, label %{done_label}"
        ));
        lines.push(format!("{body_label}:"));
        let doubled = self.temp("dv_doubled");
        lines.push(format!("%{doubled} = mul i64 %{current_idx}, 2"));
        // The key slot comes first, so `items` reads it and `values` skips it.
        let key_slot = self.temp("dv_key_slot");
        lines.push(format!("%{key_slot} = add i64 %{doubled}, 1"));
        let key_gep = self.temp("dv_key_gep");
        lines.push(format!(
            "%{key_gep} = getelementptr inbounds i64, ptr {ptr}, i64 %{key_slot}"
        ));
        let key = self.temp("dv_key");
        lines.push(format!("%{key} = load i64, ptr %{key_gep}"));
        let value_slot = self.temp("dv_value_slot");
        lines.push(format!("%{value_slot} = add i64 %{doubled}, 2"));
        let value_gep = self.temp("dv_value_gep");
        lines.push(format!(
            "%{value_gep} = getelementptr inbounds i64, ptr {ptr}, i64 %{value_slot}"
        ));
        let value = self.temp("dv_value");
        lines.push(format!("%{value} = load i64, ptr %{value_gep}"));
        if names.len() == 2 {
            self.store_int(&names[0], lines, &format!("%{key}"), false);
            self.store_int(&names[1], lines, &format!("%{value}"), false);
            env.remove(&names[0]);
            env.remove(&names[1]);
        } else {
            self.store_int(&names[0], lines, &format!("%{value}"), false);
            env.remove(&names[0]);
        }
        self.loop_stack
            .push((cont_label.clone(), done_label.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{cont_label}"));
        }
        lines.push(format!("{cont_label}:"));
        let next_idx = self.temp("dv_next");
        let current2 = self.temp("dv_counter2");
        lines.push(format!("%{current2} = load i64, ptr %{index_reg}"));
        lines.push(format!("%{next_idx} = add i64 %{current2}, 1"));
        lines.push(format!("store i64 %{next_idx}, ptr %{index_reg}"));
        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{done_label}:"));
        for name in &names {
            env.remove(name);
        }
    }

    /// Lowers `for a, b in zip(xs, ys)` and `for p in zip(xs, ys)`.
    ///
    /// The loop stops at the shorter list, which is what CPython does without
    /// `strict=`. A two-target loop binds one element from each list; a single
    /// target binds a fresh two-element tuple buffer per iteration, which the
    /// subscript and the printer already know how to read. Bool elements keep
    /// their bool-ness per target; a tuple of bools would print as ints, so
    /// the single-target form declines for bool lists.
    fn for_zip(
        &mut self,
        lines: &mut Vec<String>,
        target: &str,
        args: &[crate::ast::Argument],
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        if args.len() != 2 || args.iter().any(|argument| argument.name.is_some()) {
            panic!("zip() loop form is not supported in codegen");
        }
        let names: Vec<String> = target
            .split(',')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect();
        if names.len() != 1 && names.len() != 2 {
            panic!("zip() loop takes one or two targets");
        }
        // Each side gives its buffer operand and its length operand: a literal
        // for a compile-time length, a register loaded from the header for a
        // run-time one.
        let mut sides: Vec<(String, String, bool)> = Vec::new();
        for argument in args {
            let value = self.expression(lines, &argument.value, env);
            let side = match &value {
                CgValue::ListSlot { slot, bools, .. } => {
                    let buffer = self.slot_buffer(lines, slot);
                    let length = self.temp("zip_len");
                    lines.push(format!("%{length} = load i64, ptr %{buffer}"));
                    (format!("%{buffer}"), format!("%{length}"), *bools)
                }
                CgValue::IntList {
                    ptr,
                    len,
                    element: None,
                    bools,
                } => (format!("%{ptr}"), len.to_string(), *bools),
                CgValue::ListPtr(pointer) => {
                    let key = pointer.trim_start_matches('%').to_string();
                    let bools = self.list_bools.get(&key).copied();
                    match bools {
                        Some(bools) => {
                            let length = self.temp("zip_len");
                            lines.push(format!("%{length} = load i64, ptr {pointer}"));
                            (pointer.clone(), format!("%{length}"), bools)
                        }
                        None => panic!("zip() over a list of unknown bool-ness"),
                    }
                }
                _ => panic!("zip() loop needs plain int lists"),
            };
            sides.push(side);
        }
        let single = names.len() == 1;
        if single && (sides[0].2 || sides[1].2) {
            panic!("zip() of bool lists into one tuple declines");
        }
        let limit = match sides[0].1.parse::<i64>() {
            Ok(first) => match sides[1].1.parse::<i64>() {
                Ok(second) => first.min(second).to_string(),
                Err(_) => {
                    let other = sides[1].1.clone();
                    let shorter = self.temp("zip_shorter");
                    lines.push(format!("%{shorter} = icmp slt i64 {first}, {other}"));
                    let chosen = self.temp("zip_limit");
                    lines.push(format!(
                        "%{chosen} = select i1 %{shorter}, i64 {first}, i64 {other}"
                    ));
                    format!("%{chosen}")
                }
            },
            Err(_) => {
                let first = sides[0].1.clone();
                let second = sides[1].1.clone();
                let shorter = self.temp("zip_shorter");
                lines.push(format!("%{shorter} = icmp slt i64 {first}, {second}"));
                let chosen = self.temp("zip_limit");
                lines.push(format!(
                    "%{chosen} = select i1 %{shorter}, i64 {first}, i64 {second}"
                ));
                format!("%{chosen}")
            }
        };
        let index_reg = self.temp("zip_index");
        lines.push(format!("%{index_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index_reg}"));
        let check_label = self.block("zip_check");
        let body_label = self.block("zip_body");
        let cont_label = self.block("zip_cont");
        let done_label = self.block("zip_done");
        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{check_label}:"));
        let counter = self.temp("zip_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index_reg}"));
        let cond = self.temp("zip_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{counter}, {limit}"));
        lines.push(format!(
            "br i1 %{cond}, label %{body_label}, label %{done_label}"
        ));
        lines.push(format!("{body_label}:"));
        let offset = self.temp("zip_offset");
        lines.push(format!("%{offset} = add i64 %{counter}, 1"));
        let mut elements: Vec<String> = Vec::new();
        for (position, (base, _, _)) in sides.iter().enumerate() {
            let gep = self.temp(&format!("zip_gep{position}"));
            lines.push(format!(
                "%{gep} = getelementptr inbounds i64, ptr {base}, i64 %{offset}"
            ));
            let loaded = self.temp(&format!("zip_elem{position}"));
            lines.push(format!("%{loaded} = load i64, ptr %{gep}"));
            elements.push(loaded);
        }
        if single {
            let tuple = self.temp("zip_tuple");
            lines.push(format!("%{tuple} = call ptr @malloc(i64 24)"));
            let header = self.temp("zip_header");
            lines.push(format!(
                "%{header} = getelementptr inbounds i64, ptr %{tuple}, i64 0"
            ));
            lines.push(format!("store i64 2, ptr %{header}"));
            for (position, element) in elements.iter().enumerate() {
                let slot = self.temp(&format!("zip_slot{position}"));
                lines.push(format!(
                    "%{slot} = getelementptr inbounds i64, ptr %{tuple}, i64 {}",
                    position + 1
                ));
                lines.push(format!("store i64 %{element}, ptr %{slot}"));
            }
            self.list_open.insert(tuple.clone(), '(');
            env.insert(
                names[0].clone(),
                CgValue::IntList {
                    ptr: tuple,
                    len: 2,
                    element: None,
                    bools: false,
                },
            );
        } else {
            // Bind through the environment, not a stack slot: the same target
            // name may be an int in one zip loop and a bool in the next, and a
            // slot refuses that change of kind.
            let first = if sides[0].2 {
                CgValue::Bool(format!("%{}", elements[0]))
            } else {
                CgValue::Int(format!("%{}", elements[0]))
            };
            let second = if sides[1].2 {
                CgValue::Bool(format!("%{}", elements[1]))
            } else {
                CgValue::Int(format!("%{}", elements[1]))
            };
            env.insert(names[0].clone(), first);
            env.insert(names[1].clone(), second);
        }
        self.loop_stack
            .push((cont_label.clone(), done_label.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{cont_label}"));
        }
        lines.push(format!("{cont_label}:"));
        let next = self.temp("zip_next");
        let current = self.temp("zip_current");
        lines.push(format!("%{current} = load i64, ptr %{index_reg}"));
        lines.push(format!("%{next} = add i64 %{current}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index_reg}"));
        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{done_label}:"));
        for name in &names {
            env.remove(name);
        }
    }

    /// Lowers `for target in range(...)` to a counter loop: the counter starts
    /// at `start` (default 0), the body runs while it is below `stop`, and the
    /// increment goes through the shared overflow check. The step must be a
    /// positive integer literal; anything else declines.
    fn for_range(
        &mut self,
        lines: &mut Vec<String>,
        target: &str,
        args: &[crate::ast::Argument],
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        if args.len() < 1 || args.len() > 3 || args.iter().any(|argument| argument.name.is_some()) {
            panic!("range() takes 1 to 3 positional arguments");
        }
        let step = if args.len() == 3 {
            match &args[2].value {
                Expr::Int(value) if *value > 0 => value.to_string(),
                _ => panic!("range() step must be a positive integer literal"),
            }
        } else {
            "1".to_string()
        };
        let (start, stop) = if args.len() == 1 {
            (
                "0".to_string(),
                self.expression(lines, &args[0].value, env).as_int(),
            )
        } else {
            (
                self.expression(lines, &args[0].value, env).as_int(),
                self.expression(lines, &args[1].value, env).as_int(),
            )
        };

        let cur = self.temp("range_cur");
        lines.push(format!("%{cur} = alloca i64"));
        lines.push(format!("store i64 {start}, ptr %{cur}"));

        let check_label = self.block("range_check");
        let body_label = self.block("range_body");
        let cont_label = self.block("range_cont");
        let done_label = self.block("range_done");

        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{check_label}:"));
        let cur_val = self.temp("range_cur_val");
        lines.push(format!("%{cur_val} = load i64, ptr %{cur}"));
        let cond = self.temp("range_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{cur_val}, {stop}"));
        lines.push(format!(
            "br i1 %{cond}, label %{body_label}, label %{done_label}"
        ));

        lines.push(format!("{body_label}:"));
        env.insert(target.to_string(), CgValue::Int(format!("%{cur_val}")));
        self.loop_stack
            .push((cont_label.clone(), done_label.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{cont_label}"));
        }

        lines.push(format!("{cont_label}:"));
        let cur_val2 = self.temp("range_cur_val2");
        lines.push(format!("%{cur_val2} = load i64, ptr %{cur}"));
        let cur_val2_reg = format!("%{cur_val2}");
        let next = self.temp("range_next");
        self.checked_int(lines, "add", &cur_val2_reg, &step, &next);
        lines.push(format!("store i64 %{next}, ptr %{cur}"));
        lines.push(format!("br label %{check_label}"));

        lines.push(format!("{done_label}:"));
        env.remove(target);
    }

    /// Iterates a native string: each character becomes a freshly allocated
    /// one-byte string bound to the target, the same extraction as string
    /// indexing without the bounds check (the counter is always in range).
    /// A string global knows its length at compile time; a string pointer
    /// measures it with `strlen`.
    fn for_string(
        &mut self,
        lines: &mut Vec<String>,
        target: &str,
        container: &CgValue,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        let (global, size, pointer, len) = match container {
            CgValue::Str(global) => {
                // The declared global size includes the NUL terminator.
                let size = self.string_len(global);
                (Some(global.as_str()), size, None, (size - 1).to_string())
            }
            CgValue::StrPtr(pointer) => {
                let length = self.temp("for_str_len");
                lines.push(format!("%{length} = call i64 @strlen(ptr {pointer})"));
                (None, 0, Some(pointer.as_str()), format!("%{length}"))
            }
            _ => unreachable!("string iteration reached a non-string value"),
        };
        let i_reg = self.temp("for_str_i");
        lines.push(format!("%{i_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{i_reg}"));
        let check = self.block("for_str_check");
        let body_lbl = self.block("for_str_body");
        let cont = self.block("for_str_cont");
        let done = self.block("for_str_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let i_val = self.temp("for_str_ival");
        lines.push(format!("%{i_val} = load i64, ptr %{i_reg}"));
        let cond = self.temp("for_str_cond");
        lines.push(format!("%{cond} = icmp slt i64 %{i_val}, {len}"));
        lines.push(format!("br i1 %{cond}, label %{body_lbl}, label %{done}"));
        lines.push(format!("{body_lbl}:"));
        let char_ptr = self.temp("for_str_char");
        if let Some(global) = global {
            lines.push(format!(
                "%{char_ptr} = getelementptr inbounds [{size} x i8], ptr @{global}, i64 0, i64 %{i_val}"
            ));
        } else if let Some(pointer) = pointer {
            lines.push(format!(
                "%{char_ptr} = getelementptr inbounds i8, ptr {pointer}, i64 %{i_val}"
            ));
        }
        let byte = self.temp("for_str_byte");
        lines.push(format!("%{byte} = load i8, ptr %{char_ptr}"));
        let buffer = self.temp("for_str_buf");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 2)"));
        lines.push(format!("store i8 %{byte}, ptr %{buffer}"));
        let nul = self.temp("for_str_nul");
        lines.push(format!(
            "%{nul} = getelementptr inbounds i8, ptr %{buffer}, i64 1"
        ));
        lines.push(format!("store i8 0, ptr %{nul}"));
        env.insert(target.to_string(), CgValue::StrPtr(format!("%{buffer}")));
        self.loop_stack.push((cont.clone(), done.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{cont}"));
        }
        lines.push(format!("{cont}:"));
        let cur = self.temp("for_str_cur");
        lines.push(format!("%{cur} = load i64, ptr %{i_reg}"));
        let i_next = self.temp("for_str_inext");
        lines.push(format!("%{i_next} = add i64 %{cur}, 1"));
        lines.push(format!("store i64 %{i_next}, ptr %{i_reg}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        env.remove(target);
    }

    fn while_loop(
        &mut self,
        lines: &mut Vec<String>,
        condition: &Expr,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        let check_label = self.block("while_check");
        let body_label = self.block("while_body");
        let done_label = self.block("while_done");

        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{check_label}:"));

        let cond_val = self.expression(lines, condition, env);
        let test = self.truth_test(lines, cond_val);
        lines.push(format!(
            "br i1 %{test}, label %{body_label}, label %{done_label}"
        ));

        lines.push(format!("{body_label}:"));
        self.loop_stack
            .push((check_label.clone(), done_label.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{check_label}"));
        }

        lines.push(format!("{done_label}:"));
    }

    /// Closes a branch with an explicit end block, returning its label as the
    /// predecessor for phi nodes at the merge point (or None if terminated).
    fn close_branch(
        &mut self,
        lines: &mut Vec<String>,
        merge: &str,
        terminated: bool,
    ) -> Option<String> {
        if terminated {
            return None;
        }
        let end = self.block("branch_end");
        lines.push(format!("br label %{end}"));
        lines.push(format!("{end}:"));
        lines.push(format!("br label %{merge}"));
        Some(end)
    }

    /// Builds phi nodes for values that differ across two control-flow paths.
    fn merge_envs(
        &mut self,
        lines: &mut Vec<String>,
        left: &Env,
        left_pred: &str,
        right: &Env,
        right_pred: &str,
    ) -> Env {
        let mut merged = Env::new();
        let mut names: Vec<&String> = left.keys().collect();
        names.sort();
        for name in names {
            let left_value = &left[name];
            let Some(right_value) = right.get(name) else {
                continue;
            };
            if left_value == right_value {
                merged.insert(name.clone(), left_value.clone());
                continue;
            }
            assert!(
                left_value.phi_compatible(right_value),
                "merging incompatible values for {name} is not compiled"
            );
            let ty = left_value.llvm_type();
            let register = self.temp("merge");
            lines.push(format!(
                "%{register} = phi {ty} [ {}, %{left_pred} ], [ {}, %{right_pred} ]",
                left_value.operand(),
                right_value.operand()
            ));
            merged.insert(name.clone(), left_value.with_register(register));
        }
        merged
    }

    fn branch(
        &mut self,
        lines: &mut Vec<String>,
        body: &[Stmt],
        env: &Env,
        label: &str,
        merge: &str,
        exit: &str,
    ) -> (Env, Option<String>) {
        lines.push(format!("{label}:"));
        let mut path_env = env.clone();
        let terminated = self.statements(lines, body, &mut path_env, exit);
        let pred = self.close_branch(lines, merge, terminated);
        (path_env, pred)
    }

    fn expression(&mut self, lines: &mut Vec<String>, expr: &Expr, env: &mut Env) -> CgValue {
        match expr {
            Expr::Int(value) => CgValue::Int(value.to_string()),
            Expr::Float(value) => CgValue::Float(float_literal(*value)),
            Expr::Neg(value) => self.neg(lines, value, env),
            Expr::String(value) => CgValue::Str(self.string_global(value)),
            Expr::Name(name) => {
                // Mutable locals live in entry-block stack slots; load from the
                // slot so loop back-edges and branch merges see the latest
                // stored value (LLVM mem2reg rebuilds SSA at -O2).
                let slot = self.slots.get(name).cloned();
                if let Some(slot) = slot {
                    let load = self.temp("load");
                    lines.push(format!("%{load} = load i64, ptr %{}", slot.ptr));
                    return if slot.is_bool {
                        CgValue::Bool(format!("%{load}"))
                    } else {
                        CgValue::Int(format!("%{load}"))
                    };
                }
                match env.get(name).cloned() {
                    Some(value) => value,
                    None => match name.as_str() {
                        "True" => CgValue::Bool("1".to_string()),
                        "False" => CgValue::Bool("0".to_string()),
                        "None" => CgValue::None,
                        _ => panic!("unknown name in codegen: {name}"),
                    },
                }
            }
            Expr::List(items) => self.list(lines, items, env, Some(('[', ']'))),
            Expr::Binary { op, left, right } => self.binary(lines, *op, left, right, env),
            Expr::Call { name, args } => self.call(lines, name, args, env),
            Expr::Element(nodes) => {
                if !crate::element::is_renderable(nodes) {
                    panic!("dynamic element expressions are not compiled");
                }
                self.element(lines, nodes, env)
            }
            Expr::Conditional {
                condition,
                then_value,
                else_value,
            } => self.conditional(lines, condition, then_value, else_value, env),
            Expr::FString(parts) => self.fstring(lines, parts, env),
            Expr::Attribute { value, name } => self.attribute(lines, value, name, env),
            Expr::MethodCall { object, name, args } => {
                self.method_call(lines, object, name, args, env)
            }
            Expr::And { left, right } => self.short_circuit(lines, true, left, right, env),
            Expr::Or { left, right } => self.short_circuit(lines, false, left, right, env),
            Expr::Not(value) => self.not_expr(lines, value, env),
            Expr::Subscript { value, index } => self.subscript(lines, value, index, env),
            Expr::Tuple(items) => self.list(lines, items, env, Some(('(', ')'))),
            Expr::Set(items) => {
                let mut value = self.list(lines, items, env, None);
                if let CgValue::IntList { element, .. } = &mut value {
                    *element = Some("set".to_string());
                }
                value
            }
            Expr::Dict(entries) => self.dict(lines, entries, env),
            Expr::ListComp { element, clauses } => {
                if clauses.len() != 1 {
                    panic!("list comp with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                self.list_comp(
                    lines,
                    element,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    false,
                    env,
                )
            }
            Expr::SetComp { element, clauses } => {
                if clauses.len() != 1 {
                    panic!("set comp with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                self.list_comp(
                    lines,
                    element,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    true,
                    env,
                )
            }
            Expr::DictComp {
                key,
                value,
                clauses,
            } => {
                if clauses.len() != 1 {
                    panic!("dict comp with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                self.dict_comp(
                    lines,
                    key,
                    value,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    env,
                )
            }
            Expr::Named { target, value } => {
                let value = self.expression(lines, value, env);
                if matches!(value, CgValue::Int(_) | CgValue::Bool(_)) {
                    let is_bool = matches!(value, CgValue::Bool(_));
                    self.store_int(target, lines, &value.as_int(), is_bool);
                    env.remove(target);
                } else {
                    self.slots.remove(target);
                    env.insert(target.clone(), value.clone());
                }
                value
            }
            Expr::Lambda {
                parameters,
                defaults,
                body,
            } => {
                if defaults.iter().any(Option::is_some) || parameters.len() != 1 {
                    panic!("lambda with defaults or multiple params is not compiled");
                }
                let [param] = parameters.as_slice() else {
                    panic!("lambda with zero or multiple params is not compiled");
                };
                let lambda_name = format!("rune_lambda_{}", self.next);
                self.next += 1;

                // Build the lambda function body: entry -> eval body -> ret.
                let mut lambda_lines = Vec::new();
                lambda_lines.push(format!(
                    "define i64 @{}(i64 %{{}}) {{",
                    symbol(&lambda_name)
                ));
                lambda_lines.push("entry:".to_string());
                lambda_lines.push("%retval = alloca i64".to_string());
                lambda_lines.push("store i64 0, ptr %retval".to_string());

                // Bind the parameter to %0 (first arg).
                let param_slot = self.temp("lambda_param");
                lambda_lines.push(format!("%{} = alloca i64", param_slot));
                lambda_lines.push(format!("store i64 %0, ptr %{}", param_slot));

                // Evaluate the body with the parameter bound.
                let mut lambda_env = Env::new();
                lambda_env.insert(param.clone(), CgValue::Int(format!("%{}", param_slot)));
                let body_value = self.expression(&mut lambda_lines, body, &mut lambda_env);
                let body_i = self.as_i64(&mut lambda_lines, body_value);
                lambda_lines.push(format!("store i64 {}, ptr %retval", body_i));
                lambda_lines.push(format!("br label %exit"));
                lambda_lines.push("exit:".to_string());
                lambda_lines.push("%result = load i64, ptr %retval".to_string());
                lambda_lines.push("ret i64 %result".to_string());
                lambda_lines.push("}".to_string());

                self.lambdas.push((lambda_name.clone(), lambda_lines));
                // Register the signature so `call` can resolve the lambda
                // symbol while codegen of the enclosing function is still in
                // progress (the lambda is emitted later in `module`).
                self.signatures.insert(lambda_name.clone(), Vec::new());

                CgValue::Fn {
                    name: lambda_name.clone(),
                    pointer: lambda_name.clone(),
                }
            }
            Expr::GenExpr { element, clauses } => {
                if clauses.len() != 1 {
                    panic!("gen expr with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                // Generator expression is materialized eagerly into a list.
                self.list_comp(
                    lines,
                    element,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    false,
                    env,
                )
            }
            Expr::Slice { .. } | Expr::Named { .. } | Expr::Set(_) => {
                panic!("this expression is not compiled")
            }
        }
    }

    /// Python's unary minus on ints and bools, with overflow checking.
    fn neg(&mut self, lines: &mut Vec<String>, value: &Expr, env: &mut Env) -> CgValue {
        let value = self.expression(lines, value, env).as_int();
        let temp = self.temp("neg");
        self.checked_int(lines, "sub", "0", &value, &temp);
        CgValue::Int(format!("%{temp}"))
    }

    /// Python `not`: always yields a bool, for any truth-testable value.
    fn not_expr(&mut self, lines: &mut Vec<String>, value: &Expr, env: &mut Env) -> CgValue {
        let value = self.expression(lines, value, env);
        let test = self.truth_test(lines, value);
        let negated = self.temp("not");
        lines.push(format!("%{negated} = xor i1 %{test}, true"));
        self.bool_value(lines, &negated)
    }

    /// Short-circuit `and`/`or` that returns the operand Python returns.
    /// Only uniform bool or int operands lower natively; mixed types and
    /// strings/lists decline to the interpreter through `try_emit_ir`.
    fn short_circuit(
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

    fn conditional(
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
    fn fstring(
        &mut self,
        lines: &mut Vec<String>,
        parts: &[crate::ast::FStringPart],
        env: &mut Env,
    ) -> CgValue {
        use crate::ast::FStringPart;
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
                        // None interpolates as the literal text "None".
                        CgValue::None => format.push_str("None"),
                        CgValue::ListSlot { .. } => {
                            panic!("a slotted list in an f-string declines")
                        }
                        // An exception in an f-string declines: the compiled
                        // path has no `str()` for it yet.
                        CgValue::Exception { .. } => {
                            panic!("an exception in an f-string is not compiled");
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
    fn format_buffer(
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

    fn element(
        &mut self,
        lines: &mut Vec<String>,
        nodes: &[crate::element::Node],
        env: &mut Env,
    ) -> CgValue {
        let mut format = String::new();
        let mut arguments = Vec::new();
        self.element_nodes(lines, nodes, env, &mut format, &mut arguments);
        self.format_buffer(lines, &format, arguments)
    }

    fn element_pointer(
        &mut self,
        lines: &mut Vec<String>,
        nodes: &[crate::element::Node],
        env: &mut Env,
    ) -> String {
        match self.element(lines, nodes, env) {
            CgValue::StrPtr(pointer) => pointer,
            _ => unreachable!("format_buffer always returns a string pointer"),
        }
    }

    fn element_nodes(
        &mut self,
        lines: &mut Vec<String>,
        nodes: &[crate::element::Node],
        env: &mut Env,
        format: &mut String,
        arguments: &mut Vec<String>,
    ) {
        use crate::element::{AttributeValue, Node};
        for node in nodes {
            match node {
                Node::Text { value, .. } => format.push_str(&value.replace('%', "%%")),
                Node::Expression { source, .. } => {
                    let expression =
                        crate::parser::parse_expression(source).expect("template expression");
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
                                let expression = crate::parser::parse_expression(source)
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
                    let expression =
                        crate::parser::parse_expression(condition).expect("template condition");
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
                    let expression =
                        crate::parser::parse_expression(iterable).expect("template loop");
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
                                let expression = crate::parser::parse_expression(source)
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
    fn bool_value(&mut self, lines: &mut Vec<String>, test: &str) -> CgValue {
        let value = self.temp("bool");
        lines.push(format!("%{value} = zext i1 %{test} to i64"));
        CgValue::Bool(format!("%{value}"))
    }

    /// The pointer to `True` or `False` for a bool register.
    fn bool_text(&mut self, lines: &mut Vec<String>, value: &str) -> String {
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
    fn string_pointer(&mut self, lines: &mut Vec<String>, value: &str) -> String {
        let global = self.string_global(value);
        let len = self.string_len(&global);
        let pointer = self.temp("str");
        lines.push(format!(
            "%{pointer} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
        ));
        pointer
    }

    /// Tests a value the way Python tests it in a condition.
    fn truth_test(&mut self, lines: &mut Vec<String>, value: CgValue) -> String {
        match value {
            // Testing an exception declines: CPython always reads an
            // exception as true, whatever its message holds.
            CgValue::Exception { .. } => panic!("an exception cannot be tested"),
            CgValue::ListSlot { .. } => panic!("a slotted list cannot be tested yet"),
            CgValue::Int(value) | CgValue::Bool(value) => {
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne i64 {value}, 0"));
                test
            }
            // None is falsy, like 0 and False.
            CgValue::None => {
                let test = self.temp("test");
                lines.push(format!("%{test} = icmp ne i64 0, 0"));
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

    fn pointer_test(&mut self, lines: &mut Vec<String>, pointer: &str) -> String {
        let length = self.temp("len");
        lines.push(format!("%{length} = call i64 @strlen(ptr {pointer})"));
        let test = self.temp("test");
        lines.push(format!("%{test} = icmp ne i64 %{length}, 0"));
        test
    }

    /// Appends one runtime value to a format string and its arguments.
    fn format_value(
        &mut self,
        lines: &mut Vec<String>,
        value: CgValue,
        format: &mut String,
        arguments: &mut Vec<String>,
    ) {
        match value {
            // None renders as the literal text "None".
            CgValue::None => format.push_str("None"),
            CgValue::Exception { .. } => panic!("an exception cannot be formatted"),
            CgValue::ListSlot { .. } => panic!("a slotted list cannot be formatted yet"),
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
    fn constructor(&mut self, class: &Class) -> Vec<String> {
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

    fn method_call(
        &mut self,
        lines: &mut Vec<String>,
        object: &Expr,
        name: &str,
        args: &[crate::ast::Argument],
        env: &mut Env,
    ) -> CgValue {
        let object = self.expression(lines, object, env);
        // Built-in string methods on strings. The operand is a global
        // reference for literals and a pointer register for f-strings.
        let string_operand = match &object {
            CgValue::Str(global) => Some(format!("@{global}")),
            CgValue::StrPtr(pointer) => Some(pointer.clone()),
            _ => None,
        };
        if let Some(operand) = string_operand {
            if matches!(name, "upper" | "lower") && args.is_empty() {
                let method_name = format!("str_{name}");
                self.signatures.insert(method_name.clone(), vec![]);
                self.pointer_signatures.insert(method_name.clone(), vec![]);
                self.pointer_returns
                    .insert(method_name.clone(), PointerReturn::Text);
                let call = self.temp("call");
                lines.push(format!(
                    "%{call} = call ptr @rune_{method_name}(ptr {operand})"
                ));
                return CgValue::StrPtr(format!("%{call}"));
            }
            if name == "replace" && args.len() == 2 && args.iter().all(|a| a.name.is_none()) {
                let old = self.string_operand(lines, &args[0].value, env);
                let new = self.string_operand(lines, &args[1].value, env);
                let (Some(old), Some(new)) = (old, new) else {
                    panic!("replace needs two string arguments");
                };
                let call = self.temp("call");
                lines.push(format!(
                    "%{call} = call ptr @rune_str_replace(ptr {operand}, ptr {old}, ptr {new})"
                ));
                return CgValue::StrPtr(format!("%{call}"));
            }
            if name == "find" && args.len() == 1 && args[0].name.is_none() {
                let needle = self.expression(lines, &args[0].value, env);
                let needle = match &needle {
                    CgValue::Str(global) => Some(format!("@{global}")),
                    CgValue::StrPtr(pointer) => Some(pointer.clone()),
                    _ => None,
                };
                let Some(needle) = needle else {
                    panic!("find needs a string needle");
                };
                return self.str_find(lines, &operand, &needle);
            }
            if matches!(name, "strip" | "lstrip" | "rstrip") && args.is_empty() {
                // Bit 0 strips the left edge, bit 1 the right edge. A strip
                // with a character set declines, because the set changes the
                // result and the fallback raises nothing we can reproduce.
                let mode = match name {
                    "strip" => 3,
                    "lstrip" => 1,
                    _ => 2,
                };
                let call = self.temp("call");
                lines.push(format!(
                    "%{call} = call ptr @rune_str_strip(ptr {operand}, i64 {mode})"
                ));
                return CgValue::StrPtr(format!("%{call}"));
            }
            if matches!(name, "startswith" | "endswith")
                && args.len() == 1
                && args[0].name.is_none()
            {
                let argument = self.expression(lines, &args[0].value, env);
                let prefix = match &argument {
                    CgValue::Str(global) => Some(format!("@{global}")),
                    CgValue::StrPtr(pointer) => Some(pointer.clone()),
                    _ => None,
                };
                let Some(prefix) = prefix else {
                    panic!("startswith and endswith need a string argument");
                };
                return self.str_prefix(lines, &operand, &prefix, name == "endswith");
            }
            if name == "split" && args.len() == 1 && args[0].name.is_none() {
                let Expr::String(separator) = &args[0].value else {
                    panic!("split needs a literal separator");
                };
                if separator.is_empty() || separator.contains('\0') {
                    panic!("split needs a non-empty separator without NUL");
                }
                if let CgValue::Str(global) = &object {
                    if self
                        .str_values
                        .get(global)
                        .is_some_and(|value| value.contains('\0'))
                    {
                        panic!("split of a string holding NUL declines");
                    }
                }
                let separator_ptr = self.string_operand(lines, &args[0].value, env);
                let Some(separator_ptr) = separator_ptr else {
                    panic!("split needs a literal separator");
                };
                return self.str_split(lines, &operand, &separator_ptr);
            }
            panic!("method call on string not supported: {name}");
        }
        // `list.reverse()`: swap the slots in place and return None. The buffer
        // already holds every element, so no capacity tracking is needed; a
        // nested, mixed or set list declines, because its slots are not plain
        // integers.
        if name == "reverse" && args.is_empty() {
            if let CgValue::ListSlot {
                slot, buffer_key, ..
            } = &object
            {
                let (slot, buffer_key) = (slot.clone(), buffer_key.clone());
                self.list_consts.remove(&buffer_key);
                let buffer = self.slot_buffer(lines, &slot);
                let count = self.temp("lrev_count");
                lines.push(format!("%{count} = load i64, ptr %{buffer}"));
                return self.list_reverse(lines, &format!("%{buffer}"), &format!("%{count}"));
            }
            if let CgValue::IntList {
                ptr,
                len,
                element: None,
                ..
            } = &object
            {
                let (ptr, len) = (ptr.clone(), *len);
                // Printing a literal reads its folded form keyed by this
                // buffer, so a mutation must drop that entry or the print
                // would show the list before the reversal.
                self.list_consts.remove(&ptr);
                let len_str = len.to_string();
                return self.list_reverse(lines, &format!("%{ptr}"), &len_str);
            }
            panic!("reverse needs a plain int list");
        }
        // `list.append(value)` on a slotted variable: the slot is stable, so
        // growth inside a loop reloads the current buffer every iteration and
        // stores the new one back.
        if name == "append" && args.len() == 1 && args[0].name.is_none() {
            if let CgValue::ListSlot {
                slot,
                buffer_key,
                bools,
                empty,
            } = &object
            {
                let (slot, buffer_key) = (slot.clone(), buffer_key.clone());
                let (bools, empty) = (*bools, *empty);
                if !self.capped_ptrs.contains(&buffer_key)
                    || self.escaped_ptrs.contains(&buffer_key)
                {
                    panic!("append form is not supported in codegen");
                }
                let value = self.expression(lines, &args[0].value, env);
                let effective_bools = if empty {
                    matches!(value, CgValue::Bool(_))
                } else if bools {
                    if !matches!(value, CgValue::Bool(_)) {
                        panic!("appending an int to a bool list declines");
                    }
                    true
                } else {
                    if !matches!(value, CgValue::Int(_)) {
                        panic!("appending a bool to an int list declines");
                    }
                    false
                };
                let value_i = self.as_i64(lines, value);
                let buffer = self.slot_buffer(lines, &slot);
                let current = self.list_append(lines, &buffer, &value_i);
                let current_key = current.trim_start_matches('%').to_string();
                lines.push(format!("store ptr {current}, ptr {slot}"));
                self.capped_ptrs.remove(&buffer_key);
                self.capped_ptrs.insert(current_key.clone());
                self.list_bools.insert(current_key.clone(), effective_bools);
                self.list_consts.remove(&buffer_key);
                if let Some(open) = self.list_open.remove(&buffer_key) {
                    self.list_open.insert(current_key.clone(), open);
                }
                for entry in env.values_mut() {
                    match entry {
                        CgValue::ListSlot {
                            slot: entry_slot,
                            buffer_key: entry_key,
                            bools: entry_bools,
                            empty: entry_empty,
                        } if *entry_slot == slot => {
                            *entry_key = current_key.clone();
                            *entry_bools = effective_bools;
                            *entry_empty = false;
                        }
                        CgValue::IntList { ptr, .. } if *ptr == buffer_key => {
                            *entry = CgValue::ListPtr(format!("%{current_key}"));
                        }
                        CgValue::ListPtr(pointer)
                            if pointer.trim_start_matches('%') == buffer_key =>
                        {
                            *entry = CgValue::ListPtr(format!("%{current_key}"));
                        }
                        _ => {}
                    }
                }
                return CgValue::None;
            }
        }
        // `list.append(value)`: write the value past the last element, growing
        // the buffer with realloc when it is full. Growth moves the buffer, so
        // this only lowers outside a loop (an SSA pointer defined before the
        // loop would go stale on later iterations) and on a buffer nothing
        // else stored a copy of. The variable becomes a run-time list view
        // afterwards, because its length stops being a compile-time constant.
        if name == "append" && args.len() == 1 && args[0].name.is_none() {
            let (old_ptr, bools, empty) = match &object {
                CgValue::IntList {
                    ptr,
                    len,
                    element: None,
                    bools,
                } => (ptr.clone(), *bools, *len == 0),
                CgValue::ListPtr(pointer) => {
                    let key = pointer.trim_start_matches('%').to_string();
                    let bools = self.list_bools.get(&key).copied();
                    match bools {
                        Some(bools) => (key, bools, false),
                        None => panic!("append needs a list of known bool-ness"),
                    }
                }
                _ => panic!("append needs a plain int list"),
            };
            if !self.capped_ptrs.contains(&old_ptr)
                || self.escaped_ptrs.contains(&old_ptr)
                || !self.loop_stack.is_empty()
            {
                panic!("append form is not supported in codegen");
            }
            let value = self.expression(lines, &args[0].value, env);
            let effective_bools = if empty {
                matches!(value, CgValue::Bool(_))
            } else if bools {
                if !matches!(value, CgValue::Bool(_)) {
                    panic!("appending an int to a bool list declines");
                }
                true
            } else {
                if !matches!(value, CgValue::Int(_) | CgValue::Bool(_)) {
                    panic!("append needs an integer value");
                }
                // A bool appended to an int list makes it mixed, which prints
                // a shape this path cannot reproduce.
                if matches!(value, CgValue::Bool(_)) {
                    panic!("appending a bool to an int list declines");
                }
                false
            };
            let value_i = self.as_i64(lines, value);
            let current = self.list_append(lines, &old_ptr, &value_i);
            let current_key = current.trim_start_matches('%').to_string();
            self.capped_ptrs.remove(&old_ptr);
            self.capped_ptrs.insert(current_key.clone());
            self.list_bools.insert(current_key.clone(), effective_bools);
            self.list_consts.remove(&old_ptr);
            if let Some(open) = self.list_open.remove(&old_ptr) {
                self.list_open.insert(current_key.clone(), open);
            }
            // Every name sharing this buffer must follow it, including aliases
            // the checker does not track as lists.
            for entry in env.values_mut() {
                let replacement = match entry {
                    CgValue::IntList { ptr, .. } if *ptr == old_ptr => {
                        Some((std::mem::take(ptr), CgValue::ListPtr(format!("%{current}"))))
                    }
                    CgValue::ListPtr(pointer) if pointer.trim_start_matches('%') == old_ptr => {
                        Some((
                            std::mem::take(pointer),
                            CgValue::ListPtr(format!("%{current}")),
                        ))
                    }
                    _ => None,
                };
                if let Some((_, value)) = replacement {
                    *entry = value;
                }
            }
            return CgValue::None;
        }
        // `list.index(value)`: the first position of `value`. An absent value
        // takes the runtime error branch, like a bad subscript does, instead
        // of returning CPython's ValueError sentinel.
        if name == "index" && args.len() == 1 && args[0].name.is_none() {
            if let CgValue::IntList {
                ptr,
                len,
                element: None,
                ..
            } = &object
            {
                let value = self.expression(lines, &args[0].value, env);
                if !matches!(value, CgValue::Int(_) | CgValue::Bool(_)) {
                    panic!("list.index needs an integer value");
                }
                let value_i = self.as_i64(lines, value);
                let (ptr, len) = (ptr.clone(), *len);
                return self.list_index(lines, &ptr, len, &value_i);
            }
            panic!("list.index needs a plain int list");
        }
        // `list.count(value)`: the same linear walk `in` uses, counting every
        // match instead of stopping at the first. A nested, mixed or set list,
        // or a non-integer value, declines.
        if name == "count" && args.len() == 1 && args[0].name.is_none() {
            if let CgValue::IntList {
                ptr,
                len,
                element: None,
                ..
            } = &object
            {
                let value = self.expression(lines, &args[0].value, env);
                if !matches!(value, CgValue::Int(_) | CgValue::Bool(_)) {
                    panic!("list.count needs an integer value");
                }
                let value_i = self.as_i64(lines, value);
                let (ptr, len) = (ptr.clone(), *len);
                return self.list_count(lines, &ptr, len, &value_i);
            }
        }
        // `dict.get(key, default)`: the default lands in the result slot first,
        // so a missing key simply leaves it there.
        if name == "get" && args.len() == 2 {
            if let CgValue::Dict { ptr, .. } = &object {
                let ptr = ptr.clone();
                let key = self.expression(lines, &args[0].value, env);
                let default = self.expression(lines, &args[1].value, env);
                // A string key would reach the scan as a pointer, where it
                // could match a value by accident, so anything that is not an
                // integer declines.
                if !matches!(key, CgValue::Int(_) | CgValue::Bool(_))
                    || !matches!(default, CgValue::Int(_) | CgValue::Bool(_))
                {
                    panic!("dict.get needs integer keys and defaults");
                }
                let key_val = self.as_i64(lines, key);
                let default_val = self.as_i64(lines, default);
                return self.dict_get_or(lines, &ptr, &key_val, &default_val);
            }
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

    fn attribute(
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
    fn set_attribute(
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

    /// Branches to the function's shared `zerodiv` block when the divisor is
    /// zero, so an unchecked `sdiv`/`srem` never yields a poison value.
    fn checked_divisor(&mut self, lines: &mut Vec<String>, right: &str) {
        let is_zero = self.temp("div_zero");
        lines.push(format!("%{is_zero} = icmp eq i64 {right}, 0"));
        let ok = self.block("div_ok");
        lines.push(format!("br i1 %{is_zero}, label %zerodiv, label %{ok}"));
        lines.push(format!("{ok}:"));
        self.zerodiv_used = true;
    }

    /// Emits an overflow-checked i64 operation and returns its value. The
    /// overflow branch jumps to the function's shared `overflow` block.
    fn checked_int(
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
    fn arith(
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
            BinaryOp::Div => {
                self.checked_divisor(lines, right);
                lines.push(format!("%{temp} = sdiv i64 {left}, {right}"));
            }
            BinaryOp::Mod => {
                self.checked_divisor(lines, right);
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

    fn string_global(&mut self, value: &str) -> String {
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
        self.str_values.insert(name.clone(), value.to_string());
        name
    }

    /// Concatenates two native strings into a fresh run-time buffer, the
    /// same malloc-without-free convention as the string methods and the
    /// f-string buffers. The sizes go through the shared checked-add path,
    /// so an absurd allocation raises OverflowError like every other
    /// overflow.
    fn string_concat(
        &mut self,
        lines: &mut Vec<String>,
        left: &CgValue,
        right: &CgValue,
    ) -> CgValue {
        let left_ptr = self.as_ptr(lines, left.clone());
        let right_ptr = self.as_ptr(lines, right.clone());
        let left_len = self.temp("concat_left_len");
        lines.push(format!("%{left_len} = call i64 @strlen(ptr {left_ptr})"));
        let right_len = self.temp("concat_right_len");
        lines.push(format!("%{right_len} = call i64 @strlen(ptr {right_ptr})"));
        let left_len_reg = format!("%{left_len}");
        let right_len_reg = format!("%{right_len}");
        let total = self.temp("concat_total");
        self.checked_int(lines, "add", &left_len_reg, &right_len_reg, &total);
        let total_reg = format!("%{total}");
        let one = "1".to_string();
        let size = self.temp("concat_size");
        self.checked_int(lines, "add", &total_reg, &one, &size);
        let buffer = self.temp("concat_buf");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 %{size})"));
        let copy = self.temp("concat_copy");
        lines.push(format!(
            "%{copy} = call ptr @strcpy(ptr %{buffer}, ptr {left_ptr})"
        ));
        let append = self.temp("concat_append");
        lines.push(format!(
            "%{append} = call ptr @strcat(ptr %{buffer}, ptr {right_ptr})"
        ));
        CgValue::StrPtr(format!("%{buffer}"))
    }

    /// Builds an int list. `printable` selects the delimiters of the literal
    /// printed form registered for `print`: lists use `[1, 2]`, tuples
    /// `(1, 2)` (with a trailing comma for one element); sets pass `None`
    /// because CPython's set print order is not stable. The form is only
    /// registered when every element is an integer literal.
    fn list(
        &mut self,
        lines: &mut Vec<String>,
        items: &[Expr],
        env: &mut Env,
        printable: Option<(char, char)>,
    ) -> CgValue {
        let len = items.len();
        let width = len + 1;
        // One spare word below the count slot holds the capacity, so a later
        // `append` can grow the buffer without changing the layout every
        // reader already uses: the count stays at index 0 and element `i`
        // stays at index `i + 1`.
        let raw = self.temp("list_raw");
        lines.push(format!(
            "%{raw} = call ptr @malloc(i64 {})",
            (width + 1) * 8
        ));
        let ptr = self.temp("list");
        lines.push(format!(
            "%{ptr} = getelementptr inbounds i64, ptr %{raw}, i64 1"
        ));
        let capacity_slot = self.temp("list_capacity");
        lines.push(format!(
            "%{capacity_slot} = getelementptr inbounds i64, ptr %{ptr}, i64 -1"
        ));
        lines.push(format!("store i64 {len}, ptr %{capacity_slot}"));
        self.capped_ptrs.insert(ptr.clone());
        let header = self.temp("header");
        lines.push(format!(
            "%{header} = getelementptr inbounds [{width} x i64], ptr %{ptr}, i64 0, i64 0"
        ));
        lines.push(format!("store i64 {len}, ptr %{header}"));
        let mut element = None;
        let mut bools = true;
        let mut consts: Option<Vec<String>> = printable.map(|_| Vec::new());
        let mut has_bool = false;
        let mut nested = 0usize;
        let mut inner_shapes: Vec<(char, bool)> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let value = self.expression(lines, item, env);
            // Nested lists store their inner pointer in the slot; only a
            // uniform nested list can be read back safely, so mixed lists
            // decline (#238, plan 0bis).
            if let CgValue::ListPtr(inner) = &value {
                self.escaped_ptrs
                    .insert(inner.trim_start_matches('%').to_string());
            }
            if let CgValue::ListSlot { buffer_key, .. } = &value {
                self.escaped_ptrs.insert(buffer_key.clone());
            }
            if matches!(value, CgValue::IntList { .. }) {
                // The inner buffer's pointer is stored in this list's slot, so
                // it escapes: a later append must not move it under us.
                if let CgValue::IntList { ptr: inner, .. } = &value {
                    self.escaped_ptrs.insert(inner.clone());
                }
                if let CgValue::IntList {
                    ptr: inner,
                    element: None,
                    bools: inner_bools,
                    ..
                } = &value
                {
                    let open = self.list_open.get(inner).copied().unwrap_or('[');
                    inner_shapes.push((open, *inner_bools));
                }
                if element.is_some() {
                    panic!("mixed list elements are not compiled");
                }
                if matches!(
                    value,
                    CgValue::IntList {
                        element: Some(_),
                        ..
                    }
                ) {
                    // A tagged inner list (nested, mixed or instance
                    // elements) has no safe read-back through a list view,
                    // which carries neither the tag nor the bools flag, so
                    // the outer list declines (#244).
                    panic!("nested list elements must be plain int or bool lists");
                }
                if matches!(value, CgValue::IntList { bools: true, len, .. } if len > 0) {
                    // Same for a non-empty all-bool inner list: the list
                    // view would bind the raw bits for True/False (#244).
                    panic!("nested lists of booleans are not compiled");
                }
                nested += 1;
            }
            // String elements have no safe i64 form: as_i64 would store the
            // pointer bits as the element (a miscompile), so the list
            // declines at construction (#211). Nested lists keep their
            // existing pointer storage.
            if matches!(value, CgValue::Str(_) | CgValue::StrPtr(_)) {
                panic!("string list elements are not compiled");
            }
            if let CgValue::Instance { class, .. } = &value {
                element = Some(class.clone());
            }
            if matches!(value, CgValue::Bool(_)) {
                has_bool = true;
            }
            if !matches!(value, CgValue::Bool(_)) {
                bools = false;
            }
            match &value {
                CgValue::Int(text) if text.parse::<i64>().is_ok() => {
                    if let Some(values) = consts.as_mut() {
                        values.push(text.clone());
                    }
                }
                _ => consts = None,
            }
            let value = self.as_i64(lines, value);
            let slot = self.temp("slot");
            lines.push(format!(
                "%{slot} = getelementptr inbounds [{width} x i64], ptr %{ptr}, i64 0, i64 {}",
                index + 1
            ));
            lines.push(format!("store i64 {value}, ptr %{slot}"));
        }
        if let Some((open, close)) = printable {
            self.list_open.insert(ptr.clone(), open);
            if let Some(values) = consts {
                let joined = values.join(", ");
                let text = if open == '(' && values.len() == 1 {
                    format!("({joined},)")
                } else {
                    format!("{open}{joined}{close}")
                };
                self.list_consts.insert(ptr.clone(), text);
            }
        }
        if nested > 0 {
            if nested != items.len() {
                panic!("mixed list elements are not compiled");
            }
            element = Some("list".to_string());
            if inner_shapes.len() == items.len() {
                self.list_inner_open.insert(ptr.clone(), inner_shapes);
            }
        }
        if has_bool && !bools {
            // A mixed bool/int list loses per-element bool-ness: a
            // subscript would print the number for a True element, so the
            // list tags itself mixed and readers decline.
            if element.is_some() {
                panic!("mixed list elements are not compiled");
            }
            element = Some("mixed".to_string());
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
    fn dict(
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
    fn dict_get(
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
    fn list_comp(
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
        // Bool-ness of the source decides how the result prints when the
        // element is the loop target itself. A nested, mixed or set element
        // has no single bool-ness, so the result stays unprintable.
        let source_bools = match &source {
            CgValue::IntList {
                element: None,
                bools,
                ..
            } => Some(*bools),
            CgValue::ListPtr(pointer) => self
                .list_bools
                .get(pointer.trim_start_matches('%'))
                .copied(),
            _ => None,
        };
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
        // Whether any element expression produced a bool, and whether the
        // element is the loop target itself, which inherits the source
        // list's bool-ness.
        let mut element_is_bool = false;
        let is_loop_target = matches!(element, Expr::Name(name) if name == target);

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
        // A bool element expression makes every element a bool.
        element_is_bool |= matches!(elem_val, CgValue::Bool(_));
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
            // Record the bool-ness only when it is proven: a bool element
            // expression, or the loop target over a list of known bool-ness.
            // Anything else stays unprintable rather than risk printing a
            // `1` where Python prints `True`.
            let bools = if element_is_bool {
                Some(true)
            } else if is_loop_target {
                source_bools
            } else if Self::arithmetic_over_target(element, target) {
                // Arithmetic over the loop target and integer literals always
                // yields an int, so the list prints numbers.
                Some(false)
            } else {
                None
            };
            if let Some(bools) = bools {
                self.list_bools.insert(ptr.clone(), bools);
            }
            CgValue::ListPtr(format!("%{ptr}"))
        }
    }

    /// Builds a dict from `{key: value for target in iterable [if condition]}`.
    /// Only int keys/values and a single `for` clause are supported.
    fn dict_comp(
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
    fn set_contains(
        &mut self,
        lines: &mut Vec<String>,
        container: &Expr,
        key: &Expr,
        env: &mut Env,
    ) -> CgValue {
        let container_val = self.expression(lines, container, env);
        if matches!(container_val, CgValue::Str(_) | CgValue::StrPtr(_)) {
            // String membership: a substring search. UTF-8
            // self-synchronization makes the byte-level search
            // codepoint-exact, and the empty needle finds the container,
            // like CPython's `"" in s`.
            let key_val = self.expression(lines, key, env);
            if !matches!(key_val, CgValue::Str(_) | CgValue::StrPtr(_)) {
                panic!("string membership needs a string needle");
            }
            let hay = self.as_ptr(lines, container_val.clone());
            let needle = self.as_ptr(lines, key_val.clone());
            let found_ptr = self.temp("strstr_res");
            lines.push(format!(
                "%{found_ptr} = call ptr @strstr(ptr {hay}, ptr {needle})"
            ));
            let found = self.temp("strstr_found");
            lines.push(format!("%{found} = icmp ne ptr %{found_ptr}, null"));
            let found_i = self.temp("strstr_found_i");
            lines.push(format!("%{found_i} = zext i1 %{found} to i64"));
            return CgValue::Int(found_i);
        }
        // Dict membership tests the keys, never the values, which is what
        // CPython does for `key in dict`. The scan walks the flat key and
        // value array the same way the subscript does.
        if let CgValue::Dict { ptr, .. } = container_val {
            let ptr = ptr.clone();
            let key = self.expression(lines, key, env);
            if !matches!(key, CgValue::Int(_) | CgValue::Bool(_)) {
                panic!("dict membership needs an integer key");
            }
            let key_val = self.as_i64(lines, key);
            return self.dict_contains(lines, &ptr, &key_val);
        }
        let CgValue::IntList { ptr, len, .. } = container_val else {
            panic!("set membership needs a set in codegen");
        };
        let key = self.expression(lines, key, env);
        if !matches!(key, CgValue::Int(_) | CgValue::Bool(_)) {
            panic!("list membership needs an int key");
        }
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
    fn list_slot(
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
            CgValue::ListSlot { slot, bools, .. } => {
                let buffer = self.slot_buffer(lines, &slot);
                let length = self.temp("len");
                lines.push(format!("%{length} = load i64, ptr %{buffer}"));
                (format!("%{buffer}"), format!("%{length}"), bools)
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
    fn subscript(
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
        // String indexing: the character becomes a fresh one-byte string.
        if matches!(container_value, CgValue::Str(_) | CgValue::StrPtr(_)) {
            return self.string_index(lines, &container_value, index, env);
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
        // A uniform nested list stores inner pointers; rebuild the
        // runtime-length list view instead of exposing the raw bits (#238).
        if let CgValue::IntList {
            element: Some(tag), ..
        } = &container_value
        {
            if tag == "mixed" {
                // Per-element bool-ness is lost; the fallback prints
                // True/False correctly.
                panic!("subscripting a mixed list declines");
            }
            if tag == "zipped" {
                // A materialized zip element is a pointer the list view
                // would hand back as raw bits; decline whole.
                panic!("subscripting a materialized zip declines");
            }
            if tag == "list" {
                let (slot, _) = self.list_slot(lines, container, index, env);
                let loaded = self.temp("nested_load");
                lines.push(format!("%{loaded} = load i64, ptr {slot}"));
                let inner = self.temp("nested_inner");
                lines.push(format!("%{inner} = inttoptr i64 %{loaded} to ptr"));
                return CgValue::ListPtr(format!("%{inner}"));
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

    /// Indexes a native string: the character at `index` becomes a freshly
    /// allocated one-byte string. Negative indices count from the end and an
    /// out-of-range index reports the IndexError convention, mirroring the
    /// list path. A string global knows its length at compile time; a string
    /// pointer measures it with `strlen`.
    fn string_index(
        &mut self,
        lines: &mut Vec<String>,
        container: &CgValue,
        index: &Expr,
        env: &mut Env,
    ) -> CgValue {
        let (global, size, pointer, len) = match container {
            CgValue::Str(global) => {
                // The declared global size includes the NUL terminator.
                let size = self.string_len(global);
                (Some(global.as_str()), size, None, (size - 1).to_string())
            }
            CgValue::StrPtr(pointer) => {
                let length = self.temp("str_len");
                lines.push(format!("%{length} = call i64 @strlen(ptr {pointer})"));
                (None, 0, Some(pointer.as_str()), format!("%{length}"))
            }
            _ => unreachable!("string indexing reached a non-string value"),
        };
        let idx = self.expression(lines, index, env).as_int();
        let idx_slot = self.temp("sidx");
        lines.push(format!("%{idx_slot} = alloca i64"));
        lines.push(format!("store i64 {idx}, ptr %{idx_slot}"));
        let negative = self.temp("sidx_neg");
        lines.push(format!("%{negative} = icmp slt i64 {idx}, 0"));
        let adjust = self.block("sidx_adjust");
        let check = self.block("sidx_check");
        lines.push(format!(
            "br i1 %{negative}, label %{adjust}, label %{check}"
        ));
        lines.push(format!("{adjust}:"));
        let fixed = self.temp("sidx_fixed");
        lines.push(format!("%{fixed} = add i64 {idx}, {len}"));
        lines.push(format!("store i64 %{fixed}, ptr %{idx_slot}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let pos = self.temp("sidx_pos");
        lines.push(format!("%{pos} = load i64, ptr %{idx_slot}"));
        let low = self.temp("sidx_low");
        lines.push(format!("%{low} = icmp slt i64 %{pos}, 0"));
        let high = self.temp("sidx_high");
        lines.push(format!("%{high} = icmp sge i64 %{pos}, {len}"));
        let bad = self.temp("sidx_bad");
        lines.push(format!("%{bad} = or i1 %{low}, %{high}"));
        let ok = self.block("sidx_ok");
        let err = self.block("sidx_err");
        lines.push(format!("br i1 %{bad}, label %{err}, label %{ok}"));
        lines.push(format!("{err}:"));
        let message = self.string_global("IndexError: string index out of range\n");
        lines.push(format!("call i32 (ptr, ...) @printf(ptr @{message})"));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
        lines.push(format!("{ok}:"));
        let char_ptr = self.temp("sidx_char");
        if let Some(global) = global {
            lines.push(format!(
                "%{char_ptr} = getelementptr inbounds [{size} x i8], ptr @{global}, i64 0, i64 %{pos}"
            ));
        } else if let Some(pointer) = pointer {
            lines.push(format!(
                "%{char_ptr} = getelementptr inbounds i8, ptr {pointer}, i64 %{pos}"
            ));
        }
        let byte = self.temp("sidx_byte");
        lines.push(format!("%{byte} = load i8, ptr %{char_ptr}"));
        let buffer = self.temp("sidx_buf");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 2)"));
        lines.push(format!("store i8 %{byte}, ptr %{buffer}"));
        let nul = self.temp("sidx_nul");
        lines.push(format!(
            "%{nul} = getelementptr inbounds i8, ptr %{buffer}, i64 1"
        ));
        lines.push(format!("store i8 0, ptr %{nul}"));
        CgValue::StrPtr(format!("%{buffer}"))
    }

    /// Slices a native string: `container[start:stop]` becomes a freshly
    /// allocated substring. Negative bounds count from the end, out-of-range
    /// bounds clamp into `[0, len]` and `stop < start` yields the empty
    /// string: a slice never raises, unlike indexing. A string global knows
    /// its length at compile time; a string pointer measures it with
    /// `strlen`. The buffer holds `size + 1` bytes (the NUL included).
    fn string_slice(
        &mut self,
        lines: &mut Vec<String>,
        container: &CgValue,
        start: &Option<Box<Expr>>,
        stop: &Option<Box<Expr>>,
        env: &mut Env,
    ) -> CgValue {
        let (global, size_arr, pointer, len) = match container {
            CgValue::Str(global) => {
                // The declared global size includes the NUL terminator.
                let size = self.string_len(global);
                (Some(global.as_str()), size, None, (size - 1).to_string())
            }
            CgValue::StrPtr(pointer) => {
                let length = self.temp("sslice_len");
                lines.push(format!("%{length} = call i64 @strlen(ptr {pointer})"));
                (None, 0, Some(pointer.as_str()), format!("%{length}"))
            }
            _ => unreachable!("string slicing reached a non-string value"),
        };
        let start_reg = self.temp("sslice_start");
        lines.push(format!("%{start_reg} = alloca i64"));
        match start {
            Some(expr) => {
                let value = self.expression(lines, expr, env);
                let val = self.as_i64(lines, value);
                lines.push(format!("store i64 {val}, ptr %{start_reg}"));
            }
            None => lines.push(format!("store i64 0, ptr %{start_reg}")),
        }
        let stop_reg = self.temp("sslice_stop");
        lines.push(format!("%{stop_reg} = alloca i64"));
        match stop {
            Some(expr) => {
                let value = self.expression(lines, expr, env);
                let val = self.as_i64(lines, value);
                lines.push(format!("store i64 {val}, ptr %{stop_reg}"));
            }
            None => lines.push(format!("store i64 {len}, ptr %{stop_reg}")),
        }
        let s0 = self.temp("sslice_s0");
        lines.push(format!("%{s0} = load i64, ptr %{start_reg}"));
        let p0 = self.temp("sslice_p0");
        lines.push(format!("%{p0} = load i64, ptr %{stop_reg}"));
        // Negative bounds count from the end.
        let s_neg = self.temp("sslice_sneg");
        lines.push(format!("%{s_neg} = icmp slt i64 %{s0}, 0"));
        let s_adj = self.temp("sslice_sadj");
        lines.push(format!("%{s_adj} = add i64 %{s0}, {len}"));
        let s1 = self.temp("sslice_s1");
        lines.push(format!(
            "%{s1} = select i1 %{s_neg}, i64 %{s_adj}, i64 %{s0}"
        ));
        let p_neg = self.temp("sslice_pneg");
        lines.push(format!("%{p_neg} = icmp slt i64 %{p0}, 0"));
        let p_adj = self.temp("sslice_padj");
        lines.push(format!("%{p_adj} = add i64 %{p0}, {len}"));
        let p1 = self.temp("sslice_p1");
        lines.push(format!(
            "%{p1} = select i1 %{p_neg}, i64 %{p_adj}, i64 %{p0}"
        ));
        // Clamp both bounds into [0, len].
        let s_lo = self.temp("sslice_slo");
        lines.push(format!("%{s_lo} = icmp slt i64 %{s1}, 0"));
        let s2 = self.temp("sslice_s2");
        lines.push(format!("%{s2} = select i1 %{s_lo}, i64 0, i64 %{s1}"));
        let s_hi = self.temp("sslice_shi");
        lines.push(format!("%{s_hi} = icmp sgt i64 %{s2}, {len}"));
        let s3 = self.temp("sslice_s3");
        lines.push(format!("%{s3} = select i1 %{s_hi}, i64 {len}, i64 %{s2}"));
        let p_hi = self.temp("sslice_phi");
        lines.push(format!("%{p_hi} = icmp sgt i64 %{p1}, {len}"));
        let p2 = self.temp("sslice_p2");
        lines.push(format!("%{p2} = select i1 %{p_hi}, i64 {len}, i64 %{p1}"));
        // size = max(0, stop - start): stop < start yields the empty string.
        let raw = self.temp("sslice_raw");
        lines.push(format!("%{raw} = sub i64 %{p2}, %{s3}"));
        let neg = self.temp("sslice_negsize");
        lines.push(format!("%{neg} = icmp slt i64 %{raw}, 0"));
        let size = self.temp("sslice_size");
        lines.push(format!("%{size} = select i1 %{neg}, i64 0, i64 %{raw}"));
        // The substring: a fresh buffer of size + 1 bytes, NUL included.
        let cap = self.temp("sslice_cap");
        lines.push(format!("%{cap} = add i64 %{size}, 1"));
        let buffer = self.temp("sslice_buf");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 %{cap})"));
        // The copy starts at the start offset, not at the string head.
        let src_ptr = self.temp("sslice_src");
        if let Some(global) = global {
            lines.push(format!(
                "%{src_ptr} = getelementptr inbounds [{size_arr} x i8], ptr @{global}, i64 0, i64 %{s3}"
            ));
        } else if let Some(pointer) = pointer {
            lines.push(format!(
                "%{src_ptr} = getelementptr inbounds i8, ptr {pointer}, i64 %{s3}"
            ));
        }
        lines.push(format!(
            "call void @memcpy(ptr %{buffer}, ptr %{src_ptr}, i64 %{size})"
        ));
        let nul = self.temp("sslice_nul");
        lines.push(format!(
            "%{nul} = getelementptr inbounds i8, ptr %{buffer}, i64 %{size}"
        ));
        lines.push(format!("store i8 0, ptr %{nul}"));
        CgValue::StrPtr(format!("%{buffer}"))
    }

    /// Produces a new list from `container[start:stop]` (no step). Elements
    /// are copied into a freshly allocated record, so the result is an
    /// independent `IntList`. Negative bounds follow Python semantics.
    fn slice_expr(
        &mut self,
        lines: &mut Vec<String>,
        container: &Expr,
        start: &Option<Box<Expr>>,
        stop: &Option<Box<Expr>>,
        env: &mut Env,
    ) -> CgValue {
        let container_value = self.expression(lines, container, env);
        // String slicing: the substring is a fresh byte-range copy (#222).
        if matches!(container_value, CgValue::Str(_) | CgValue::StrPtr(_)) {
            return self.string_slice(lines, &container_value, start, stop, env);
        }
        let CgValue::IntList {
            ptr,
            len,
            bools,
            element,
            ..
        } = container_value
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

        // The slice is a run-time list, so the printer needs its bool-ness to
        // know whether to write True and False. A nested, mixed or set source
        // has no single bool-ness, so the slice stays unprintable.
        if element.is_none() {
            self.list_bools.insert(new_ptr.clone(), bools);
        }
        CgValue::ListPtr(format!("%{new_ptr}"))
    }

    /// Stores an integer value into `object[index]` after bounds checking,
    /// shared by item assignment and the augmented assignment targets.
    fn set_slot(
        &mut self,
        lines: &mut Vec<String>,
        object: &str,
        index: &Expr,
        value: CgValue,
        env: &mut Env,
    ) {
        let target = Expr::Name(object.to_string());
        // Assigning into a nested-list slot would overwrite the inner
        // pointer; decline and let the fallback replace the element (#238).
        let container_value = self.expression(lines, &target, env);
        if let CgValue::IntList {
            element: Some(tag), ..
        } = &container_value
        {
            if tag == "list" || tag == "zipped" {
                panic!("cannot assign into a nested list slot");
            }
        }
        // Storing a list pointer in a slot lets it escape, like a field does.
        match &value {
            CgValue::IntList { ptr, .. } => {
                self.escaped_ptrs.insert(ptr.clone());
            }
            CgValue::ListPtr(pointer) => {
                self.escaped_ptrs
                    .insert(pointer.trim_start_matches('%').to_string());
            }
            CgValue::ListSlot { buffer_key, .. } => {
                self.escaped_ptrs.insert(buffer_key.clone());
            }
            _ => {}
        }
        let (slot, _) = self.list_slot(lines, &target, index, env);
        let value = value.as_int();
        lines.push(format!("store i64 {value}, ptr {slot}"));
        if let Some(CgValue::IntList { bools, .. }) = env.get_mut(object) {
            *bools = false;
        }
        if let Some(CgValue::ListSlot { bools, empty, .. }) = env.get_mut(object) {
            *bools = false;
            *empty = false;
        }
    }

    /// Binds `a, b = <int list>` from the list's slots (header at slot 0,
    /// elements from slot 1). Every source element must be provably an int
    /// (an `Int`/`Neg` literal or a name bound to an `Int` env value),
    /// except all-bool lists, which bind as bools so they print True and
    /// False; a length mismatch or an unprovable element declines. A
    /// variable-held list relies on the all-bool flag alone: mixed-bool/int
    /// and string element lists through variables are a documented
    /// limitation until `IntList` tracks element kinds.
    fn unpack_tuple(
        &mut self,
        lines: &mut Vec<String>,
        value: &CgValue,
        source: &Expr,
        items: &[Expr],
        env: &mut Env,
    ) {
        let CgValue::IntList {
            ptr, len, bools, ..
        } = value
        else {
            panic!("tuple unpacking needs an int list");
        };
        if *len != items.len() {
            panic!("tuple unpacking length mismatch");
        }
        if !*bools {
            match source {
                Expr::List(elements) | Expr::Tuple(elements) => {
                    for element in elements {
                        let provable = match element {
                            Expr::Int(_) | Expr::Neg(_) => true,
                            Expr::Name(name) => {
                                matches!(env.get(name), Some(CgValue::Int(_)))
                            }
                            _ => false,
                        };
                        if !provable {
                            panic!("tuple unpacking needs int elements");
                        }
                    }
                }
                // A variable-held list carries no element-kind signal:
                // bools=false cannot tell ints from mixed bools or nested
                // pointers, so the unpacking declines unless every element
                // is a bool, which the flag proves (#211). The element-kind
                // tag stack restores the native int path.
                _ => panic!("variable list unpacking needs bool elements"),
            }
        }
        for (index, item) in items.iter().enumerate() {
            let Expr::Name(name) = item else {
                panic!("tuple unpacking needs name targets");
            };
            let offset = index + 1;
            let elem_ptr = self.temp("unpack_ptr");
            lines.push(format!(
                "%{elem_ptr} = getelementptr inbounds i64, ptr %{ptr}, i64 {offset}"
            ));
            let elem_val = self.temp("unpack_val");
            lines.push(format!("%{elem_val} = load i64, ptr %{elem_ptr}"));
            let bound = if *bools {
                CgValue::Bool(format!("%{elem_val}"))
            } else {
                CgValue::Int(format!("%{elem_val}"))
            };
            env.insert(name.clone(), bound);
        }
    }

    fn binary(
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
                // String concatenation: two globals fold at compile time;
                // any other string pair copies at run time into a fresh
                // buffer. Mixed types decline, because CPython raises
                // TypeError.
                if op == BinaryOp::Add
                    && matches!(left_val, CgValue::Str(_) | CgValue::StrPtr(_))
                    && matches!(right_val, CgValue::Str(_) | CgValue::StrPtr(_))
                {
                    return self.string_concat(lines, &left_val, &right_val);
                }
                // List concatenation over two plain int or bool lists: the
                // result is a fresh buffer holding both element runs, and the
                // header carries the combined count. A nested, mixed or set
                // list, or two lists that disagree on bool-ness, declines,
                // because CPython would print a shape this path cannot.
                if op == BinaryOp::Add {
                    if let (
                        CgValue::IntList {
                            ptr: left_ptr,
                            len: left_len,
                            element: None,
                            bools: left_bools,
                        },
                        CgValue::IntList {
                            ptr: right_ptr,
                            len: right_len,
                            element: None,
                            bools: right_bools,
                        },
                    ) = (&left_val, &right_val)
                    {
                        // An empty list carries no bool-ness of its own, so
                        // it takes the bool-ness of the side that has
                        // elements; two lists that disagree on bool-ness would
                        // print a mixed shape this path cannot.
                        let bools = match (left_len, right_len, left_bools, right_bools) {
                            (0, 0, _, right) => *right,
                            (0, _, _, right) => *right,
                            (_, 0, left, _) => *left,
                            (left, right, left_bools, right_bools) => {
                                if left_bools != right_bools {
                                    panic!("concatenating lists of mixed bool-ness declines");
                                }
                                let _ = (left, right);
                                *left_bools
                            }
                        };
                        {
                            let (left_ptr, left_len) = (left_ptr.clone(), *left_len);
                            let (right_ptr, right_len) = (right_ptr.clone(), *right_len);
                            return self.list_concat(
                                lines, &left_ptr, left_len, &right_ptr, right_len, bools,
                            );
                        }
                    }
                }
                // String repetition, on either side of the operator:
                // `'ab' * 3` and `3 * 'ab'` both copy the string three times
                // into a fresh buffer. A bool count declines, because CPython
                // reads it as an int and the compiled path keeps the two
                // apart on purpose.
                if op == BinaryOp::Mul {
                    let left_string = Self::string_pointer_of(&left_val);
                    let right_string = Self::string_pointer_of(&right_val);
                    let left_count = Self::int_operand_of(&left_val);
                    let right_count = Self::int_operand_of(&right_val);
                    if let (Some(pointer), Some(count)) = (left_string, right_count) {
                        return self.string_repeat(lines, &pointer, &count);
                    }
                    if let (Some(pointer), Some(count)) = (right_string, left_count) {
                        return self.string_repeat(lines, &pointer, &count);
                    }
                }
                if is_float {
                    let left_f = match left_val {
                        CgValue::Float(v) => self.float_operand(&v),
                        CgValue::Int(v) | CgValue::Bool(v) => {
                            let tmp = self.temp("float_conv");
                            lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                            format!("%{tmp}")
                        }
                        _ => panic!("float operation with non-numeric operand"),
                    };
                    let right_f = match right_val {
                        CgValue::Float(v) => self.float_operand(&v),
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
                    CgValue::Float(v) => self.float_operand(&v),
                    CgValue::Int(v) | CgValue::Bool(v) => {
                        let tmp = self.temp("float_conv");
                        lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                        format!("%{tmp}")
                    }
                    _ => panic!("float operation with non-numeric operand"),
                };
                let right_f = match right_val {
                    CgValue::Float(v) => self.float_operand(&v),
                    CgValue::Int(v) | CgValue::Bool(v) => {
                        let tmp = self.temp("float_conv");
                        lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                        format!("%{tmp}")
                    }
                    _ => panic!("float operation with non-numeric operand"),
                };
                // Float division by zero raises ZeroDivisionError in CPython
                // too; the fdiv would otherwise yield an infinity. The check
                // branches to the shared zerodiv block (#214).
                let zero = self.temp("fdiv_zero");
                lines.push(format!("%{zero} = fcmp oeq double {right_f}, 0.0"));
                let ok = self.block("fdiv_ok");
                lines.push(format!("br i1 %{zero}, label %zerodiv, label %{ok}"));
                lines.push(format!("{ok}:"));
                self.zerodiv_used = true;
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
                        CgValue::Float(v) => self.float_operand(&v),
                        CgValue::Int(v) | CgValue::Bool(v) => {
                            let tmp = self.temp("float_conv");
                            lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                            format!("%{tmp}")
                        }
                        _ => panic!("float comparison with non-numeric operand"),
                    };
                    let right_f = match right_val {
                        CgValue::Float(v) => self.float_operand(&v),
                        CgValue::Int(v) | CgValue::Bool(v) => {
                            let tmp = self.temp("float_conv");
                            lines.push(format!("%{} = sitofp i64 {} to double", tmp, v));
                            format!("%{tmp}")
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
                // None equality folds at emit time: None == None is True,
                // None against any other value is False, and != inverts;
                // CPython never raises for == / !=. Ordering with None
                // keeps declining (the as_int panic below).
                if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                    && (matches!(left_val, CgValue::None) || matches!(right_val, CgValue::None))
                {
                    let equal =
                        matches!(left_val, CgValue::None) && matches!(right_val, CgValue::None);
                    let constant = equal == matches!(op, BinaryOp::Eq);
                    let test = self.temp("none_cmp");
                    let opcode = if constant { "eq" } else { "ne" };
                    lines.push(format!("%{test} = icmp {opcode} i64 0, 0"));
                    return self.bool_value(lines, &test);
                }
                // String comparison compares the NUL-terminated contents
                // with strcmp: equality and ordering alike, because UTF-8
                // byte order matches code point order. Mixed types decline,
                // because CPython's `s == 1` is False and `s < 1` is a
                // TypeError, which the fallback renders.
                let is_string =
                    |value: &CgValue| matches!(value, CgValue::Str(_) | CgValue::StrPtr(_));
                if is_string(&left_val) && is_string(&right_val) {
                    let left_ptr = self.as_ptr(lines, left_val.clone());
                    let right_ptr = self.as_ptr(lines, right_val.clone());
                    let cmp = self.temp("strcmp");
                    lines.push(format!(
                        "%{cmp} = call i32 @strcmp(ptr {left_ptr}, ptr {right_ptr})"
                    ));
                    let zero = self.temp("str_zero");
                    let opcode = match op {
                        BinaryOp::Lt => "slt",
                        BinaryOp::Gt => "sgt",
                        BinaryOp::Le => "sle",
                        BinaryOp::Ge => "sge",
                        BinaryOp::Eq => "eq",
                        BinaryOp::Ne => "ne",
                        _ => unreachable!(),
                    };
                    lines.push(format!("%{zero} = icmp {opcode} i32 %{cmp}, 0"));
                    return self.bool_value(lines, &zero);
                }
                if is_string(&left_val) || is_string(&right_val) {
                    panic!("string comparison is not supported in codegen");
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
                self.checked_divisor(lines, &right_i);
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
                return self.int_pow(lines, &left_i, &right_i, &temp);
            }
        }
    }

    /// Integer exponentiation by a run-time loop, shared by `**` and
    /// `pow()`. The multiplication goes through the shared checked overflow
    /// path, so a power exceeding i64 raises OverflowError like every other
    /// overflow instead of wrapping silently to a wrong result.
    fn int_pow(
        &mut self,
        lines: &mut Vec<String>,
        base: &str,
        exponent: &str,
        temp: &str,
    ) -> CgValue {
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
        lines.push(format!("%{cond} = icmp slt i64 %{i_val}, {exponent}"));
        lines.push(format!("br i1 %{cond}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let cur = self.temp("pow_cur");
        lines.push(format!("%{cur} = load i64, ptr %{result_reg}"));
        let multiplied = self.temp("pow_mul");
        self.checked_int(lines, "mul", &format!("%{cur}"), base, &multiplied);
        lines.push(format!("store i64 %{multiplied}, ptr %{result_reg}"));
        let next_i = self.temp("pow_next_i");
        lines.push(format!("%{next_i} = add i64 %{i_val}, 1"));
        lines.push(format!("store i64 %{next_i}, ptr %{i_reg}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        lines.push(format!("%{temp} = load i64, ptr %{result_reg}"));
        CgValue::Int(format!("%{temp}"))
    }

    fn call(
        &mut self,
        lines: &mut Vec<String>,
        name: &str,
        args: &[crate::ast::Argument],
        env: &mut Env,
    ) -> CgValue {
        // Resolve a lambda stored in a variable to its synthetic function name.
        let resolved_name: String = if let Some(CgValue::Fn { name: fn_name, .. }) = env.get(name) {
            fn_name.clone()
        } else {
            name.to_string()
        };
        let resolved_name = resolved_name.as_str();

        // `list(zip(xs, ys))` materializes the pairs into a list of tuples.
        // `zip` on its own declines, because CPython prints a zip object
        // whose repr carries a run-time address no compiled path can match.
        if resolved_name == "list"
            && !self.signatures.contains_key("list")
            && args.len() == 1
            && args[0].name.is_none()
        {
            if let Expr::Call {
                name: inner,
                args: zip_args,
            } = &args[0].value
            {
                if inner == "zip" && !self.signatures.contains_key("zip") {
                    return self.zip_materialize(lines, zip_args, env);
                }
            }
        }

        // `isinstance(value, type)` for builtin type names that the native
        // path already represents. Evaluate only the value arg; the type arg
        // is inspected as syntax because builtin type names are not runtime
        // values in the native subset. Decline when the type name is shadowed
        // by a local/slot/signature so a user binding is never misread as a
        // builtin type object.
        if resolved_name == "isinstance" && !self.signatures.contains_key("isinstance") {
            if args.len() == 2 && args[0].name.is_none() && args[1].name.is_none() {
                let is_unshadowed =
                    |tn: &str,
                     env: &Env,
                     slots: &HashMap<String, IntSlot>,
                     sigs: &HashMap<String, Vec<String>>| {
                        matches!(
                            tn,
                            "int"
                                | "bool"
                                | "float"
                                | "str"
                                | "list"
                                | "dict"
                                | "tuple"
                                | "range"
                                | "object"
                                | "function"
                        ) && !env.contains_key(tn)
                            && !slots.contains_key(tn)
                            && !sigs.contains_key(tn)
                    };
                let value = self.expression(lines, &args[0].value, env);
                if let crate::ast::Expr::Name(type_name) = &args[1].value {
                    if is_unshadowed(type_name, env, &self.slots, &self.signatures) {
                        if let Some(result) = Self::isinstance_builtin(&value, type_name) {
                            return CgValue::Bool(if result { "1" } else { "0" }.to_string());
                        }
                    }
                }
                if let crate::ast::Expr::Tuple(items) = &args[1].value {
                    let mut all_known = true;
                    let mut any_match = false;
                    for item in items {
                        let crate::ast::Expr::Name(tn) = item else {
                            all_known = false;
                            break;
                        };
                        if !is_unshadowed(tn, env, &self.slots, &self.signatures) {
                            all_known = false;
                            break;
                        }
                        match Self::isinstance_builtin(&value, tn) {
                            Some(true) => any_match = true,
                            Some(false) => {}
                            None => {
                                all_known = false;
                                break;
                            }
                        }
                    }
                    if all_known {
                        return CgValue::Bool(if any_match { "1" } else { "0" }.to_string());
                    }
                }
            }
            panic!("isinstance() form is not supported in codegen");
        }

        // `round(number)` on a numeric literal folds at compile time, before
        // the argument is evaluated: a negated float literal would otherwise
        // decline in the negation lowering. A float rounds half to even,
        // which is what CPython does, and only an int that fits i64 counts; a
        // runtime float could overflow the conversion, and the two-argument
        // form returns a float the printer declines.
        if resolved_name == "round" && !self.signatures.contains_key(resolved_name) {
            if args.len() == 1 && args[0].name.is_none() {
                let folded = match &args[0].value {
                    Expr::Int(value) => Some(*value),
                    Expr::Neg(inner) => match &**inner {
                        Expr::Int(value) => value.checked_neg(),
                        Expr::Float(value) => Self::rounded_i64(-value),
                        _ => None,
                    },
                    Expr::Float(value) => Self::rounded_i64(*value),
                    _ => None,
                };
                if let Some(value) = folded {
                    return CgValue::Int(value.to_string());
                }
                panic!("round() of a value the compile-time fold cannot prove");
            }
        }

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

        // `int(text)` on a string literal whose text is a plain decimal
        // integer: the value is known here, so the call folds to that integer.
        // A runtime string declines, because it can hold a float, whitespace or
        // a sequence CPython rejects with ValueError, and the compiled path has
        // no way to raise yet.
        if resolved_name == "int" && !self.signatures.contains_key(resolved_name) {
            if evaluated.len() == 1 && evaluated[0].0.is_none() {
                if let Expr::String(text) = &args[0].value {
                    if let Some(value) = Self::plain_decimal(text) {
                        return CgValue::Int(value.to_string());
                    }
                }
                panic!("int() of a string the compile-time check cannot prove");
            }
        }

        // `abs(x)` on an int: negate when negative through the shared
        // overflow check, so the most negative i64 raises OverflowError like
        // every other overflow path. A user-defined `abs` keeps the generic
        // call path (the signatures guard), and any non-int argument declines
        // through `as_int`.
        if resolved_name == "abs" && !self.signatures.contains_key("abs") {
            if evaluated.len() != 1 || evaluated[0].0.is_some() {
                panic!("abs() takes exactly one positional argument");
            }
            let int_value = evaluated[0].1.as_int();
            let is_neg = self.temp("abs_neg");
            lines.push(format!("%{is_neg} = icmp slt i64 {int_value}, 0"));
            let neg = self.temp("abs_neg_val");
            self.checked_int(lines, "sub", "0", &int_value, &neg);
            let result = self.temp("abs_val");
            lines.push(format!(
                "%{result} = select i1 %{is_neg}, i64 %{neg}, i64 {int_value}"
            ));
            return CgValue::Int(format!("%{result}"));
        }

        // `len(x)` on values whose length is known. Int lists and dicts carry
        // their length at compile time; string globals know their declared size
        // (NUL included, hence `- 1`); string pointers and list pointers
        // measure at run time. A user-defined `len` keeps the generic call
        // path, and any other value declines.
        if resolved_name == "len" && !self.signatures.contains_key("len") {
            if evaluated.len() != 1 || evaluated[0].0.is_some() {
                panic!("len() takes exactly one positional argument");
            }
            let value = match &evaluated[0].1 {
                CgValue::IntList { len, .. } | CgValue::Dict { len, .. } => {
                    CgValue::Int(len.to_string())
                }
                CgValue::Str(global) => CgValue::Int((self.string_len(global) - 1).to_string()),
                CgValue::StrPtr(pointer) => {
                    let call = self.temp("len_call");
                    lines.push(format!("%{call} = call i64 @strlen(ptr {pointer})"));
                    CgValue::Int(format!("%{call}"))
                }
                CgValue::ListPtr(pointer) => {
                    let call = self.temp("len_call");
                    lines.push(format!("%{call} = load i64, ptr {pointer}"));
                    CgValue::Int(format!("%{call}"))
                }
                CgValue::ListSlot { slot, .. } => {
                    let buffer = self.slot_buffer(lines, slot);
                    let call = self.temp("len_call");
                    lines.push(format!("%{call} = load i64, ptr %{buffer}"));
                    CgValue::Int(format!("%{call}"))
                }
                _ => panic!("len() of this value is not supported in codegen"),
            };
            return value;
        }

        // `sorted(list)` over a native int/bool list: copy the elements into
        // a fresh buffer and insertion-sort it, which is stable like
        // CPython's `sorted`. Index 0 of the buffer holds the count, so the
        // elements live at index 1 and up. A user-defined `sorted` keeps the
        // generic path; a nested or mixed list declines.
        if resolved_name == "sorted" && !self.signatures.contains_key(resolved_name) {
            // `reverse=True` sorts descending. The ascending run is reversed
            // afterwards, which is observationally the same as CPython's
            // stable descending sort for a list of ints and bools, where equal
            // elements are indistinguishable. Any other keyword declines.
            let descending = match evaluated.as_slice() {
                [(None, _)] => false,
                [(None, _), (Some(keyword), CgValue::Bool(flag))] if keyword == "reverse" => {
                    flag != "0"
                }
                [(None, _), (Some(keyword), _)] if keyword == "reverse" => {
                    panic!("sorted(reverse=) needs a boolean literal");
                }
                _ => panic!("sorted() form is not supported in codegen"),
            };
            let (source, len, bools, element) = match &evaluated[0].1 {
                CgValue::IntList {
                    ptr,
                    len,
                    element,
                    bools,
                } => (ptr.clone(), *len, *bools, element.clone()),
                _ => panic!("sorted() expects an int list in codegen"),
            };
            if element.is_some() {
                panic!("sorted() of a nested or mixed list is not compiled");
            }
            let out = self.temp("sorted_out");
            let width = len + 1;
            lines.push(format!("%{out} = call ptr @malloc(i64 {})", width * 8));
            let header = self.temp("sorted_header");
            lines.push(format!(
                "%{header} = getelementptr inbounds i64, ptr %{out}, i64 0"
            ));
            lines.push(format!("store i64 {len}, ptr %{header}"));
            let index = self.temp("sorted_index");
            lines.push(format!("%{index} = alloca i64"));
            lines.push(format!("store i64 0, ptr %{index}"));
            let copy_check = self.block("sorted_copy_check");
            let copy_body = self.block("sorted_copy_body");
            let sort_start = self.block("sorted_sort_start");
            lines.push(format!("br label %{copy_check}"));
            lines.push(format!("{copy_check}:"));
            let counter = self.temp("sorted_counter");
            lines.push(format!("%{counter} = load i64, ptr %{index}"));
            let condition = self.temp("sorted_condition");
            lines.push(format!("%{condition} = icmp slt i64 %{counter}, {len}"));
            lines.push(format!(
                "br i1 %{condition}, label %{copy_body}, label %{sort_start}"
            ));
            lines.push(format!("{copy_body}:"));
            let slot = self.temp("sorted_slot");
            lines.push(format!("%{slot} = add i64 %{counter}, 1"));
            let from = self.temp("sorted_from");
            lines.push(format!(
                "%{from} = getelementptr inbounds i64, ptr %{source}, i64 %{slot}"
            ));
            let value = self.temp("sorted_value");
            lines.push(format!("%{value} = load i64, ptr %{from}"));
            let to = self.temp("sorted_to");
            lines.push(format!(
                "%{to} = getelementptr inbounds i64, ptr %{out}, i64 %{slot}"
            ));
            lines.push(format!("store i64 %{value}, ptr %{to}"));
            let stepped = self.temp("sorted_stepped");
            lines.push(format!("%{stepped} = add i64 %{counter}, 1"));
            lines.push(format!("store i64 %{stepped}, ptr %{index}"));
            lines.push(format!("br label %{copy_check}"));
            lines.push(format!("{sort_start}:"));
            lines.push(format!("store i64 1, ptr %{index}"));
            let outer_check = self.block("sorted_outer_check");
            let outer_body = self.block("sorted_outer_body");
            let inner_check = self.block("sorted_inner_check");
            let inner_cond = self.block("sorted_inner_cond");
            let inner_shift = self.block("sorted_inner_shift");
            let inner_place = self.block("sorted_inner_place");
            let done = self.block("sorted_done");
            lines.push(format!("br label %{outer_check}"));
            lines.push(format!("{outer_check}:"));
            let outer = self.temp("sorted_outer");
            lines.push(format!("%{outer} = load i64, ptr %{index}"));
            let outer_condition = self.temp("sorted_outer_condition");
            // The elements live at index 1 through len, so the walk covers
            // every position up to and including the last one.
            lines.push(format!(
                "%{outer_condition} = icmp slt i64 %{outer}, {}",
                len + 1
            ));
            lines.push(format!(
                "br i1 %{outer_condition}, label %{outer_body}, label %{done}"
            ));
            lines.push(format!("{outer_body}:"));
            let key_slot = self.temp("sorted_key_slot");
            lines.push(format!("%{key_slot} = alloca i64"));
            let key_gep = self.temp("sorted_key_gep");
            lines.push(format!(
                "%{key_gep} = getelementptr inbounds i64, ptr %{out}, i64 %{outer}"
            ));
            let key = self.temp("sorted_key");
            lines.push(format!("%{key} = load i64, ptr %{key_gep}"));
            lines.push(format!("store i64 %{key}, ptr %{key_slot}"));
            let walker = self.temp("sorted_walker");
            lines.push(format!("%{walker} = alloca i64"));
            let first = self.temp("sorted_first");
            lines.push(format!("%{first} = sub i64 %{outer}, 1"));
            lines.push(format!("store i64 %{first}, ptr %{walker}"));
            lines.push(format!("br label %{inner_check}"));
            lines.push(format!("{inner_check}:"));
            let here = self.temp("sorted_here");
            lines.push(format!("%{here} = load i64, ptr %{walker}"));
            // Index 0 holds the count, so the walk stops at index 1.
            let inside = self.temp("sorted_inside");
            lines.push(format!("%{inside} = icmp sge i64 %{here}, 1"));
            lines.push(format!(
                "br i1 %{inside}, label %{inner_cond}, label %{inner_place}"
            ));
            lines.push(format!("{inner_cond}:"));
            let here_gep = self.temp("sorted_here_gep");
            lines.push(format!(
                "%{here_gep} = getelementptr inbounds i64, ptr %{out}, i64 %{here}"
            ));
            let carried = self.temp("sorted_carried");
            lines.push(format!("%{carried} = load i64, ptr %{here_gep}"));
            let key_value = self.temp("sorted_key_value");
            lines.push(format!("%{key_value} = load i64, ptr %{key_slot}"));
            let larger = self.temp("sorted_larger");
            lines.push(format!("%{larger} = icmp sgt i64 %{carried}, %{key_value}"));
            lines.push(format!(
                "br i1 %{larger}, label %{inner_shift}, label %{inner_place}"
            ));
            lines.push(format!("{inner_shift}:"));
            let moved = self.temp("sorted_moved");
            lines.push(format!("%{moved} = add i64 %{here}, 1"));
            let move_gep = self.temp("sorted_move_gep");
            lines.push(format!(
                "%{move_gep} = getelementptr inbounds i64, ptr %{out}, i64 %{moved}"
            ));
            lines.push(format!("store i64 %{carried}, ptr %{move_gep}"));
            let back = self.temp("sorted_back");
            lines.push(format!("%{back} = sub i64 %{here}, 1"));
            lines.push(format!("store i64 %{back}, ptr %{walker}"));
            lines.push(format!("br label %{inner_check}"));
            lines.push(format!("{inner_place}:"));
            let place_walker = self.temp("sorted_place_walker");
            lines.push(format!("%{place_walker} = load i64, ptr %{walker}"));
            let place_slot = self.temp("sorted_place_slot");
            lines.push(format!("%{place_slot} = add i64 %{place_walker}, 1"));
            let place_gep = self.temp("sorted_place_gep");
            lines.push(format!(
                "%{place_gep} = getelementptr inbounds i64, ptr %{out}, i64 %{place_slot}"
            ));
            let place_key = self.temp("sorted_place_key");
            lines.push(format!("%{place_key} = load i64, ptr %{key_slot}"));
            lines.push(format!("store i64 %{place_key}, ptr %{place_gep}"));
            let next_outer = self.temp("sorted_next_outer");
            lines.push(format!("%{next_outer} = add i64 %{outer}, 1"));
            lines.push(format!("store i64 %{next_outer}, ptr %{index}"));
            lines.push(format!("br label %{outer_check}"));
            lines.push(format!("{done}:"));
            if descending {
                // Reverse the element run in place; index 0 holds the count.
                let low = self.temp("srev_low");
                lines.push(format!("%{low} = alloca i64"));
                lines.push(format!("store i64 1, ptr %{low}"));
                let high = self.temp("srev_high");
                lines.push(format!("%{high} = alloca i64"));
                lines.push(format!("store i64 {len}, ptr %{high}"));
                let swap_test = self.block("srev_test");
                let swap_body = self.block("srev_body");
                let swap_done = self.block("srev_done");
                lines.push(format!("br label %{swap_test}"));
                lines.push(format!("{swap_test}:"));
                let low_value = self.temp("srev_low_value");
                lines.push(format!("%{low_value} = load i64, ptr %{low}"));
                let high_value = self.temp("srev_high_value");
                lines.push(format!("%{high_value} = load i64, ptr %{high}"));
                let crossed = self.temp("srev_crossed");
                lines.push(format!(
                    "%{crossed} = icmp uge i64 %{low_value}, %{high_value}"
                ));
                lines.push(format!(
                    "br i1 %{crossed}, label %{swap_done}, label %{swap_body}"
                ));
                lines.push(format!("{swap_body}:"));
                let low_gep = self.temp("srev_low_gep");
                lines.push(format!(
                    "%{low_gep} = getelementptr inbounds i64, ptr %{out}, i64 %{low_value}"
                ));
                let high_gep = self.temp("srev_high_gep");
                lines.push(format!(
                    "%{high_gep} = getelementptr inbounds i64, ptr %{out}, i64 %{high_value}"
                ));
                let left = self.temp("srev_left");
                lines.push(format!("%{left} = load i64, ptr %{low_gep}"));
                let right = self.temp("srev_right");
                lines.push(format!("%{right} = load i64, ptr %{high_gep}"));
                lines.push(format!("store i64 %{right}, ptr %{low_gep}"));
                lines.push(format!("store i64 %{left}, ptr %{high_gep}"));
                let next_low = self.temp("srev_next_low");
                lines.push(format!("%{next_low} = add i64 %{low_value}, 1"));
                lines.push(format!("store i64 %{next_low}, ptr %{low}"));
                let next_high = self.temp("srev_next_high");
                lines.push(format!("%{next_high} = sub i64 %{high_value}, 1"));
                lines.push(format!("store i64 %{next_high}, ptr %{high}"));
                lines.push(format!("br label %{swap_test}"));
                lines.push(format!("{swap_done}:"));
            }
            return CgValue::IntList {
                ptr: out,
                len,
                element: None,
                bools,
            };
        }

        // `any(list)` / `all(list)` over native int/bool lists: loop over
        // elements and short-circuit on the decisive value. A user-defined
        // any/all keeps the generic path; unsupported forms decline.
        if (resolved_name == "any" || resolved_name == "all")
            && !self.signatures.contains_key(resolved_name)
        {
            if evaluated.len() != 1 || evaluated[0].0.is_some() {
                panic!("any/all() form is not supported in codegen");
            }
            let is_any = resolved_name == "any";
            match &evaluated[0].1 {
                CgValue::IntList { ptr, len, .. } => {
                    let ptr = ptr.clone();
                    let len = *len;
                    let res_slot = self.temp("aa_res");
                    lines.push(format!("%{res_slot} = alloca i64"));
                    // any defaults false, all defaults true
                    let init = if is_any { "0" } else { "1" };
                    lines.push(format!("store i64 {init}, ptr %{res_slot}"));
                    let idx = self.temp("aa_i");
                    lines.push(format!("%{idx} = alloca i64"));
                    lines.push(format!("store i64 0, ptr %{idx}"));
                    let cond_bb = self.block("aa_cond");
                    let body_bb = self.block("aa_body");
                    let done_bb = self.block("aa_done");
                    let cont_bb = self.block("aa_cont");
                    lines.push(format!("br label %{cond_bb}"));
                    lines.push(format!("{cond_bb}:"));
                    let iv = self.temp("aa_iv");
                    lines.push(format!("%{iv} = load i64, ptr %{idx}"));
                    let cmp = self.temp("aa_cmp");
                    lines.push(format!("%{cmp} = icmp slt i64 %{iv}, {len}"));
                    lines.push(format!("br i1 %{cmp}, label %{body_bb}, label %{done_bb}"));
                    lines.push(format!("{body_bb}:"));
                    let ep = self.temp("aa_ep");
                    lines.push(format!(
                        "%{ep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{iv}"
                    ));
                    let ev = self.temp("aa_ev");
                    lines.push(format!("%{ev} = load i64, ptr %{ep}"));
                    let is_zero = self.temp("aa_z");
                    lines.push(format!("%{is_zero} = icmp eq i64 %{ev}, 0"));
                    if is_any {
                        // any: if non-zero => result true, break
                        let hit_bb = self.block("aa_hit");
                        lines.push(format!(
                            "br i1 %{is_zero}, label %{cont_bb}, label %{hit_bb}"
                        ));
                        lines.push(format!("{hit_bb}:"));
                        lines.push(format!("store i64 1, ptr %{res_slot}"));
                        lines.push(format!("br label %{done_bb}"));
                    } else {
                        // all: if zero => result false, break
                        let hit_bb = self.block("aa_hit");
                        lines.push(format!(
                            "br i1 %{is_zero}, label %{hit_bb}, label %{cont_bb}"
                        ));
                        lines.push(format!("{hit_bb}:"));
                        lines.push(format!("store i64 0, ptr %{res_slot}"));
                        lines.push(format!("br label %{done_bb}"));
                    }
                    lines.push(format!("{cont_bb}:"));
                    let next = self.temp("aa_next");
                    lines.push(format!("%{next} = add i64 %{iv}, 1"));
                    lines.push(format!("store i64 %{next}, ptr %{idx}"));
                    lines.push(format!("br label %{cond_bb}"));
                    lines.push(format!("{done_bb}:"));
                    let out = self.temp("aa_out");
                    lines.push(format!("%{out} = load i64, ptr %{res_slot}"));
                    return CgValue::Bool(format!("%{out}"));
                }
                _ => panic!("any/all() form is not supported in codegen"),
            }
        }

        // `min(...)`/`max(...)` over ints and bools: fold the arguments
        // pairwise with a comparison and a select, which preserves CPython's
        // first-occurrence-on-ties. All-bool arguments fold to a bool result
        // (so `max(True, False)` prints `True`); mixed int/bool declines,
        // because CPython returns the winning argument's own type. A single
        // iterable argument is supported for int/bool lists (common case).
        // A user-defined min/max keeps the generic path.
        if (resolved_name == "min" || resolved_name == "max")
            && !self.signatures.contains_key(resolved_name)
        {
            let is_min = resolved_name == "min";
            // Single iterable argument: min([..]) / max([..]) over int/bool list.
            if evaluated.len() == 1 && evaluated[0].0.is_none() {
                if let CgValue::IntList {
                    ptr, len, bools, ..
                } = &evaluated[0].1
                {
                    if *len == 0 {
                        panic!("min/max() arg is an empty sequence");
                    }
                    let ptr = ptr.clone();
                    let len = *len;
                    let bools = *bools;
                    let acc_slot = self.temp("minmax_acc");
                    lines.push(format!("%{acc_slot} = alloca i64"));
                    // load first element
                    let first_ptr = self.temp("mm_ptr0");
                    lines.push(format!(
                        "%{first_ptr} = getelementptr inbounds i64, ptr %{ptr}, i64 0"
                    ));
                    let first = self.temp("mm_val0");
                    lines.push(format!("%{first} = load i64, ptr %{first_ptr}"));
                    lines.push(format!("store i64 %{first}, ptr %{acc_slot}"));
                    let idx = self.temp("mm_i");
                    lines.push(format!("%{idx} = alloca i64"));
                    lines.push(format!("store i64 1, ptr %{idx}"));
                    let cond_bb = self.block("mm_cond");
                    let body_bb = self.block("mm_body");
                    let done_bb = self.block("mm_done");
                    lines.push(format!("br label %{cond_bb}"));
                    lines.push(format!("{cond_bb}:"));
                    let i_val = self.temp("mm_iv");
                    lines.push(format!("%{i_val} = load i64, ptr %{idx}"));
                    let cmp = self.temp("mm_cmp");
                    lines.push(format!("%{cmp} = icmp slt i64 %{i_val}, {len}"));
                    lines.push(format!("br i1 %{cmp}, label %{body_bb}, label %{done_bb}"));
                    lines.push(format!("{body_bb}:"));
                    let ep = self.temp("mm_ep");
                    lines.push(format!(
                        "%{ep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{i_val}"
                    ));
                    let ev = self.temp("mm_ev");
                    lines.push(format!("%{ev} = load i64, ptr %{ep}"));
                    let cur = self.temp("mm_cur");
                    lines.push(format!("%{cur} = load i64, ptr %{acc_slot}"));
                    let cond = self.temp("minmax_cond");
                    let op = if is_min { "sle" } else { "sge" };
                    lines.push(format!("%{cond} = icmp {op} i64 {cur}, %{ev}"));
                    let chosen = self.temp("minmax_sel");
                    lines.push(format!(
                        "%{chosen} = select i1 %{cond}, i64 {cur}, i64 %{ev}"
                    ));
                    lines.push(format!("store i64 %{chosen}, ptr %{acc_slot}"));
                    let next_i = self.temp("mm_next");
                    lines.push(format!("%{next_i} = add i64 %{i_val}, 1"));
                    lines.push(format!("store i64 %{next_i}, ptr %{idx}"));
                    lines.push(format!("br label %{cond_bb}"));
                    lines.push(format!("{done_bb}:"));
                    let out = self.temp("mm_out");
                    lines.push(format!("%{out} = load i64, ptr %{acc_slot}"));
                    if bools {
                        return CgValue::Bool(format!("%{out}"));
                    }
                    return CgValue::Int(format!("%{out}"));
                }
            }
            if evaluated.len() < 2 || evaluated.iter().any(|(arg_name, _)| arg_name.is_some()) {
                panic!("min/max form is not supported in codegen");
            }
            let all_int = evaluated
                .iter()
                .all(|(_, value)| matches!(value, CgValue::Int(_)));
            let all_bool = evaluated
                .iter()
                .all(|(_, value)| matches!(value, CgValue::Bool(_)));
            if !all_int && !all_bool {
                panic!("min/max of mixed int and bool values is not supported");
            }
            let values: Vec<String> = evaluated.iter().map(|(_, value)| value.as_int()).collect();
            let mut acc = values[0].clone();
            for next in &values[1..] {
                let cond = self.temp("minmax_cond");
                let op = if is_min { "sle" } else { "sge" };
                lines.push(format!("%{cond} = icmp {op} i64 {acc}, {next}"));
                let chosen = self.temp("minmax_sel");
                lines.push(format!(
                    "%{chosen} = select i1 %{cond}, i64 {acc}, i64 {next}"
                ));
                acc = format!("%{chosen}");
            }
            if all_bool {
                return CgValue::Bool(acc);
            }
            return CgValue::Int(acc);
        }

        // `chr(i)` of an integer literal in 1..=127 folds to a one-character
        // string global; a runtime value cannot range-check without a deopt
        // path, and codepoints 0 and 128+ do not survive `%s`-based printing
        // or single-byte encoding, so they decline. `ord(s)` reads the first
        // byte of a recorded string global when it is ASCII. A user-defined
        // chr/ord keeps the generic call path.
        if resolved_name == "chr" && !self.signatures.contains_key("chr") {
            if evaluated.len() != 1 || evaluated[0].0.is_some() {
                panic!("chr() takes exactly one positional argument");
            }
            let code = match &evaluated[0].1 {
                CgValue::Int(text) => text.parse::<i64>().ok(),
                _ => None,
            };
            let Some(code) = code else {
                panic!("chr() of this value is not supported in codegen");
            };
            if !(1..=127).contains(&code) {
                panic!("chr() of this value is not supported in codegen");
            }
            let character = char::from(code as u8);
            let global = self.string_global(&character.to_string());
            return CgValue::Str(global);
        }
        if resolved_name == "ord" && !self.signatures.contains_key("ord") {
            if evaluated.len() != 1 || evaluated[0].0.is_some() {
                panic!("ord() takes exactly one positional argument");
            }
            let CgValue::Str(global) = &evaluated[0].1 else {
                panic!("ord() of this value is not supported in codegen");
            };
            let Some(value) = self.str_values.get(global).cloned() else {
                panic!("ord() of this value is not supported in codegen");
            };
            return match value.bytes().next() {
                Some(byte) if byte < 128 => CgValue::Int(byte.to_string()),
                _ => panic!("ord() of this value is not supported in codegen"),
            };
        }

        // `pow(b, e)` on ints: the same run-time loop as `b ** e`, with the
        // same restriction that the exponent is a non-negative integer
        // literal (a negative exponent yields a float in CPython, which the
        // int loop cannot render, and a runtime exponent declines like
        // `**`). A user-defined pow keeps the generic call path.
        if resolved_name == "pow" && !self.signatures.contains_key("pow") {
            if evaluated.len() != 2 || evaluated.iter().any(|(arg_name, _)| arg_name.is_some()) {
                panic!("pow() takes exactly two positional arguments");
            }
            let base = evaluated[0].1.as_int();
            let exponent = match &evaluated[1].1 {
                CgValue::Int(text) => text.parse::<i64>().ok(),
                _ => None,
            };
            let Some(exp) = exponent else {
                panic!("pow() exponent must be a non-negative integer literal");
            };
            let result = self.temp("pow_call");
            return self.int_pow(lines, &base, &exp.to_string(), &result);
        }

        // `bool(x)` through the shared truthiness tests: ints, bools,
        // strings, string pointers, int lists and dicts already have a
        // truthiness arm; values without one decline. A user-defined bool
        // keeps the generic call path.
        if resolved_name == "bool" && !self.signatures.contains_key("bool") {
            if evaluated.len() != 1 || evaluated[0].0.is_some() {
                panic!("bool() takes exactly one positional argument");
            }
            let test = self.truth_test(lines, evaluated[0].1.clone());
            return self.bool_value(lines, &test);
        }

        // `str(x)` on an int renders through the f-string formatting
        // machinery: the value goes into a fresh snprintf buffer and comes
        // back as a string pointer. Bools, floats and every other value
        // decline on this unit. A user-defined str keeps the generic call
        // path.
        if resolved_name == "str" && !self.signatures.contains_key("str") {
            if evaluated.len() != 1 || evaluated[0].0.is_some() {
                panic!("str() takes exactly one positional argument");
            }
            match &evaluated[0].1 {
                CgValue::Int(value) => {
                    return self.format_buffer(lines, "%lld", vec![format!("i64 {value}")]);
                }
                // Bools render through bool_text into the same fresh buffer;
                // floats need the shortest round-trip repr (#175) and lists
                // need the list-print machinery, so both decline here.
                CgValue::Bool(value) => {
                    let pointer = self.bool_text(lines, value);
                    return self.format_buffer(lines, "%s", vec![format!("ptr %{pointer}")]);
                }
                _ => panic!("str() of this value is not supported in codegen"),
            }
        }

        // `divmod(a, b)` on ints: the floor-quotient and remainder pair, the
        // quotient mirroring the FloorDiv arm's correction and the remainder
        // `left - quotient * divisor` through the checked arithmetic. The
        // divisor must be a non-zero integer literal on this unit: a runtime
        // divisor would need the shared zerodiv block (PR #215), so a
        // variable or zero divisor declines and the fallback raises the
        // ZeroDivisionError like CPython. The result is a two-element int
        // list, so the tuple unpacking binds it natively. A user-defined
        // divmod keeps the generic call path.
        if resolved_name == "divmod" && !self.signatures.contains_key("divmod") {
            if evaluated.len() != 2 || evaluated.iter().any(|(arg_name, _)| arg_name.is_some()) {
                panic!("divmod() takes exactly two positional arguments");
            }
            let left = evaluated[0].1.as_int();
            let right = evaluated[1].1.as_int();
            // The divisor must be a proven non-zero integer: a literal (or a
            // negated literal) in the source, or an int the environment
            // already holds as a literal. A runtime divisor would need the
            // shared zerodiv block (PR #215), so it declines and the
            // fallback raises the ZeroDivisionError like CPython.
            let divisor = match &args[1].value {
                Expr::Int(value) => Some(*value),
                Expr::Neg(inner) => match &**inner {
                    Expr::Int(value) => Some(value.wrapping_neg()),
                    _ => None,
                },
                _ => right.parse::<i64>().ok(),
            };
            let Some(divisor) = divisor else {
                panic!("divmod() divisor must be a non-zero integer literal");
            };
            if divisor == 0 {
                panic!("divmod() divisor must be a non-zero integer literal");
            }
            let q = self.temp("divmod_q");
            lines.push(format!("%{q} = sdiv i64 {left}, {right}"));
            let r = self.temp("divmod_r");
            lines.push(format!("%{r} = srem i64 {left}, {right}"));
            let r_nonzero = self.temp("divmod_rnz");
            lines.push(format!("%{r_nonzero} = icmp ne i64 %{r}, 0"));
            let left_neg = self.temp("divmod_ln");
            lines.push(format!("%{left_neg} = icmp slt i64 {left}, 0"));
            let right_neg = self.temp("divmod_rn");
            lines.push(format!("%{right_neg} = icmp slt i64 {right}, 0"));
            let signs_differ = self.temp("divmod_sd");
            lines.push(format!(
                "%{signs_differ} = xor i1 %{left_neg}, %{right_neg}"
            ));
            let adjust = self.temp("divmod_adj");
            lines.push(format!("%{adjust} = and i1 %{r_nonzero}, %{signs_differ}"));
            let q_dec = self.temp("divmod_qdec");
            lines.push(format!("%{q_dec} = sub i64 %{q}, 1"));
            let quotient = self.temp("divmod_quot");
            lines.push(format!(
                "%{quotient} = select i1 %{adjust}, i64 %{q_dec}, i64 %{q}"
            ));
            let qb = self.temp("divmod_qb");
            let quotient_reg = format!("%{quotient}");
            self.checked_int(lines, "mul", &quotient_reg, &right, &qb);
            let qb_reg = format!("%{qb}");
            let rem = self.temp("divmod_rem");
            self.checked_int(lines, "sub", &left, &qb_reg, &rem);
            let ptr = self.temp("divmod_list");
            lines.push(format!("%{ptr} = call ptr @malloc(i64 24)"));
            let header = self.temp("divmod_header");
            lines.push(format!(
                "%{header} = getelementptr inbounds [3 x i64], ptr %{ptr}, i64 0, i64 0"
            ));
            lines.push(format!("store i64 2, ptr %{header}"));
            let slot1 = self.temp("divmod_slot1");
            lines.push(format!(
                "%{slot1} = getelementptr inbounds [3 x i64], ptr %{ptr}, i64 0, i64 1"
            ));
            lines.push(format!("store i64 %{quotient}, ptr %{slot1}"));
            let slot2 = self.temp("divmod_slot2");
            lines.push(format!(
                "%{slot2} = getelementptr inbounds [3 x i64], ptr %{ptr}, i64 0, i64 2"
            ));
            lines.push(format!("store i64 %{rem}, ptr %{slot2}"));
            // `divmod` returns a tuple, so its printed form uses parentheses.
            self.list_open.insert(ptr.clone(), '(');
            return CgValue::IntList {
                ptr,
                len: 2,
                element: None,
                bools: false,
            };
        }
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
                    // Printing a float needs Python's shortest round-trip
                    // repr; the C `%g` format is not faithful (2.0 prints as
                    // "2", 10 / 3 as "3.33333"), so decline to the interpreter
                    // rather than emit a wrong value. Native float repr is
                    // stage 2 of #150, tracked by #175.
                    CgValue::Float(_) => panic!("float printing is not compiled natively"),
                    CgValue::None => {
                        // The print path appends the trailing newline, so the
                        // global carries the text alone.
                        let message = self.string_global("None");
                        let temp = self.temp("call");
                        lines.push(format!(
                            "%{temp} = call i32 (ptr, ...) @printf(ptr @{message})"
                        ));
                    }
                    CgValue::IntList {
                        ptr,
                        len,
                        element,
                        bools,
                    } => {
                        // A list of integer literals prints its folded form;
                        // a list built at run time prints element by element.
                        // Tuples, nested lists, mixed lists and sets keep
                        // declining, because none of those has a printed form
                        // this path can reproduce (#195, #244).
                        if let Some(text) = self.list_consts.get(ptr).cloned() {
                            let global = self.string_global(&text);
                            let text_len = self.string_len(&global);
                            let str_ptr = self.temp("str");
                            lines.push(format!(
                                "%{str_ptr} = getelementptr inbounds [{text_len} x i8], ptr @{global}, i64 0, i64 0"
                            ));
                            let temp = self.temp("call");
                            lines.push(format!(
                                "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{str_ptr})"
                            ));
                        } else if element.is_none()
                            && matches!(self.list_open.get(ptr), None | Some('[') | Some('('))
                        {
                            let open = self.list_open.get(ptr).copied().unwrap_or('[');
                            self.print_int_list(
                                lines,
                                &format!("%{ptr}"),
                                &len.to_string(),
                                *bools,
                                open,
                            );
                        } else if matches!(element.as_deref(), Some("list") | Some("zipped")) {
                            let Some(shapes) = self.list_inner_open.get(ptr).cloned() else {
                                panic!("print of this list is not supported in codegen");
                            };
                            if shapes.len() != *len {
                                panic!("print of this list is not supported in codegen");
                            }
                            let open = self.list_open.get(ptr).copied().unwrap_or('[');
                            self.print_nested(lines, &format!("%{ptr}"), *len, &shapes, open);
                        } else {
                            panic!("print of this list is not supported in codegen");
                        }
                    }
                    CgValue::ListPtr(pointer) => {
                        // A run-time list keeps its count in the header slot,
                        // so the printer loads it before walking the elements.
                        if self.strlists.contains(pointer.trim_start_matches('%')) {
                            let pointer = pointer.clone();
                            self.print_str_list(lines, &pointer);
                        } else {
                            let Some(bools) = self
                                .list_bools
                                .get(pointer.trim_start_matches('%'))
                                .copied()
                            else {
                                panic!("print of this list is not supported in codegen");
                            };
                            let count = self.temp("lp_count");
                            lines.push(format!("%{count} = load i64, ptr {pointer}"));
                            self.print_int_list(lines, pointer, &format!("%{count}"), bools, '[');
                        }
                    }
                    CgValue::ListSlot {
                        slot,
                        buffer_key,
                        bools,
                        ..
                    } => {
                        // Reload the buffer, then print it like a run-time
                        // list; the folded form still applies while the
                        // buffer has not moved or grown.
                        if let Some(text) = self.list_consts.get(buffer_key).cloned() {
                            let global = self.string_global(&text);
                            let text_len = self.string_len(&global);
                            let str_ptr = self.temp("str");
                            lines.push(format!(
                                "%{str_ptr} = getelementptr inbounds [{text_len} x i8], ptr @{global}, i64 0, i64 0"
                            ));
                            let temp = self.temp("call");
                            lines.push(format!(
                                "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{str_ptr})"
                            ));
                        } else {
                            let buffer = self.slot_buffer(lines, slot);
                            let count = self.temp("lp_count");
                            lines.push(format!("%{count} = load i64, ptr %{buffer}"));
                            self.print_int_list(
                                lines,
                                &format!("%{buffer}"),
                                &format!("%{count}"),
                                *bools,
                                '[',
                            );
                        }
                    }
                    CgValue::Dict { ptr, len } => {
                        // A dict prints as `{key: value, ...}` in insertion
                        // order, which is the order the flat array holds.
                        self.print_dict(lines, &format!("%{ptr}"), *len);
                    }
                    CgValue::Exception { pointer } => {
                        // `print(e)` shows what `str(e)` shows: the message the
                        // exception was built from, read from the object.
                        let message = self.temp("exc_message");
                        let slot = self.temp("exc_message_slot");
                        lines.push(format!(
                            "%{slot} = getelementptr inbounds i8, ptr {pointer}, i64 24"
                        ));
                        lines.push(format!("%{message} = load ptr, ptr %{slot}"));
                        let temp = self.temp("call");
                        lines.push(format!(
                            "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{message})"
                        ));
                    }
                    CgValue::Dict { .. } | CgValue::Fn { .. } | CgValue::Instance { .. } => {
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
        let known_symbol = symbol(resolved_name);
        if !self.classes.contains_key(name)
            && !self.signatures.contains_key(&known_symbol)
            && !self.signatures.contains_key(resolved_name)
        {
            panic!("call to an unknown function is not compiled");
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
    fn call_arguments(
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

    fn as_ptr(&mut self, lines: &mut Vec<String>, value: CgValue) -> String {
        match value {
            CgValue::None => unreachable!("None has no pointer form"),
            // An exception has no pointer form the caller could use; the
            // panic declines the program.
            CgValue::Exception { .. } => panic!("an exception has no pointer form"),
            CgValue::ListSlot { slot, .. } => {
                let buffer = self.slot_buffer(lines, &slot);
                format!("%{buffer}")
            }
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

    /// Formats a `CgValue::Float` value as an LLVM `double` operand. Literal
    /// constants (e.g. `3.5`, `-2`) are returned as-is; registers (e.g.
    /// `fadd2`) get a `%` prefix.
    fn float_operand(&self, value: &str) -> String {
        match value.chars().next() {
            Some(c) if c.is_ascii_digit() || c == '.' || c == '-' => value.to_string(),
            _ => format!("%{value}"),
        }
    }

    fn as_i64(&mut self, lines: &mut Vec<String>, value: CgValue) -> String {
        match value {
            CgValue::Int(value) | CgValue::Bool(value) => value,
            // None has no i64 form; the panic declines the program (the
            // fallback raises the TypeError like CPython).
            CgValue::None => unreachable!("None has no i64 form"),
            // An exception has no i64 form either; the panic declines.
            CgValue::Exception { .. } => panic!("an exception has no i64 form"),
            CgValue::ListSlot { slot, .. } => {
                let buffer = self.slot_buffer(lines, &slot);
                let integer = self.temp("int");
                lines.push(format!("%{integer} = ptrtoint ptr %{buffer} to i64"));
                format!("%{integer}")
            }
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
    fn ordered_arguments(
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

    /// Lowers `split(sep)`: a run-time list whose slots hold the field
    /// pointers, in a fresh buffer whose count sits at index 0.
    ///
    /// The fields are counted first with the same `strstr` walk, so the
    /// buffer size is exact, then copied out one by one. An empty subject
    /// yields one empty field, which is what CPython does.
    fn str_split(&mut self, lines: &mut Vec<String>, subject: &str, separator: &str) -> CgValue {
        self.split_used = true;
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call ptr @rune_str_split(ptr {subject}, ptr {separator})"
        ));
        self.strlists.insert(call.clone());
        CgValue::ListPtr(format!("%{call}"))
    }

    /// Emits the run-time split helper: the fields of `%s` at `%sep`, each a
    /// fresh NUL-terminated copy, in a buffer whose count sits at index 0.
    fn str_split_runtime(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let mut lines = vec![
            "define ptr @rune_str_split(ptr %s, ptr %sep) {".to_string(),
            "entry:".to_string(),
        ];
        let sep_len = self.temp("sp_sep_len");
        lines.push(format!("%{sep_len} = call i64 @strlen(ptr %sep)"));
        let subject_len = self.temp("sp_subject_len");
        lines.push(format!("%{subject_len} = call i64 @strlen(ptr %s)"));
        // Count the fields: one plus the non-overlapping occurrences.
        let cursor = self.temp("sp_cursor");
        lines.push(format!("%{cursor} = alloca ptr"));
        lines.push(format!("store ptr %s, ptr %{cursor}"));
        let fields = self.temp("sp_fields");
        lines.push(format!("%{fields} = alloca i64"));
        lines.push(format!("store i64 1, ptr %{fields}"));
        let count_test = self.block("sp_count_test");
        let count_hit = self.block("sp_count_hit");
        let count_done = self.block("sp_count_done");
        lines.push(format!("br label %{count_test}"));
        lines.push(format!("{count_test}:"));
        let at = self.temp("sp_at");
        lines.push(format!("%{at} = load ptr, ptr %{cursor}"));
        let found = self.temp("sp_found");
        lines.push(format!("%{found} = call ptr @strstr(ptr %{at}, ptr %sep)"));
        let absent = self.temp("sp_absent");
        lines.push(format!("%{absent} = icmp eq ptr %{found}, null"));
        lines.push(format!(
            "br i1 %{absent}, label %{count_done}, label %{count_hit}"
        ));
        lines.push(format!("{count_hit}:"));
        let tally = self.temp("sp_tally");
        lines.push(format!("%{tally} = load i64, ptr %{fields}"));
        let grown = self.temp("sp_grown");
        lines.push(format!("%{grown} = add i64 %{tally}, 1"));
        lines.push(format!("store i64 %{grown}, ptr %{fields}"));
        let past = self.temp("sp_past");
        lines.push(format!(
            "%{past} = getelementptr inbounds i8, ptr %{found}, i64 %{sep_len}"
        ));
        lines.push(format!("store ptr %{past}, ptr %{cursor}"));
        lines.push(format!("br label %{count_test}"));
        lines.push(format!("{count_done}:"));
        let total = self.temp("sp_total");
        lines.push(format!("%{total} = load i64, ptr %{fields}"));
        let words = self.temp("sp_words");
        lines.push(format!("%{words} = add i64 %{total}, 1"));
        let bytes = self.temp("sp_bytes");
        lines.push(format!("%{bytes} = mul i64 %{words}, 8"));
        let buffer = self.temp("sp_buffer");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 %{bytes})"));
        let header = self.temp("sp_header");
        lines.push(format!(
            "%{header} = getelementptr inbounds i64, ptr %{buffer}, i64 0"
        ));
        lines.push(format!("store i64 %{total}, ptr %{header}"));
        // Fill pass: prev and cursor both start at the subject.
        let prev = self.temp("sp_prev");
        lines.push(format!("%{prev} = alloca ptr"));
        lines.push(format!("store ptr %s, ptr %{prev}"));
        let cursor2 = self.temp("sp_cursor2");
        lines.push(format!("%{cursor2} = alloca ptr"));
        lines.push(format!("store ptr %s, ptr %{cursor2}"));
        let index = self.temp("sp_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let fill_test = self.block("sp_fill_test");
        let fill_body = self.block("sp_fill_body");
        let fill_tail = self.block("sp_fill_tail");
        lines.push(format!("br label %{fill_test}"));
        lines.push(format!("{fill_test}:"));
        let at2 = self.temp("sp_at2");
        lines.push(format!("%{at2} = load ptr, ptr %{cursor2}"));
        let found2 = self.temp("sp_found2");
        lines.push(format!(
            "%{found2} = call ptr @strstr(ptr %{at2}, ptr %sep)"
        ));
        let absent2 = self.temp("sp_absent2");
        lines.push(format!("%{absent2} = icmp eq ptr %{found2}, null"));
        lines.push(format!(
            "br i1 %{absent2}, label %{fill_tail}, label %{fill_body}"
        ));
        lines.push(format!("{fill_body}:"));
        // One field: the bytes from prev up to the separator.
        self.split_field(&mut lines, &buffer, &prev, &found2, &index);
        let past2 = self.temp("sp_past2");
        lines.push(format!(
            "%{past2} = getelementptr inbounds i8, ptr %{found2}, i64 %{sep_len}"
        ));
        lines.push(format!("store ptr %{past2}, ptr %{prev}"));
        lines.push(format!("store ptr %{past2}, ptr %{cursor2}"));
        lines.push(format!("br label %{fill_test}"));
        lines.push(format!("{fill_tail}:"));
        let end = self.temp("sp_end");
        lines.push(format!(
            "%{end} = getelementptr inbounds i8, ptr %s, i64 %{subject_len}"
        ));
        self.split_field(&mut lines, &buffer, &prev, &end, &index);
        lines.push(format!("ret ptr %{buffer}"));
        lines.push("}".to_string());
        lines
    }

    /// Emits one field copy inside `rune_str_split`: the bytes from the prev
    /// slot up to the end pointer become a fresh string stored at the index.
    fn split_field(
        &mut self,
        lines: &mut Vec<String>,
        buffer: &str,
        prev_slot: &str,
        end_ptr: &str,
        index_slot: &str,
    ) {
        let start = self.temp("sf_start");
        lines.push(format!("%{start} = load ptr, ptr %{prev_slot}"));
        let start_int = self.temp("sf_start_int");
        lines.push(format!("%{start_int} = ptrtoint ptr %{start} to i64"));
        let end_int = self.temp("sf_end_int");
        lines.push(format!("%{end_int} = ptrtoint ptr {end_ptr} to i64"));
        let length = self.temp("sf_length");
        lines.push(format!("%{length} = sub i64 %{end_int}, %{start_int}"));
        let bytes = self.temp("sf_bytes");
        lines.push(format!("%{bytes} = add i64 %{length}, 1"));
        let field = self.temp("sf_field");
        lines.push(format!("%{field} = call ptr @malloc(i64 %{bytes})"));
        let copy = self.temp("call");
        lines.push(format!(
            "call void @memcpy(ptr %{field}, ptr %{start}, i64 %{length})"
        ));
        let terminator = self.temp("sf_terminator");
        lines.push(format!(
            "%{terminator} = getelementptr inbounds i8, ptr %{field}, i64 %{length}"
        ));
        lines.push(format!("store i8 0, ptr %{terminator}"));
        let position = self.temp("sf_position");
        lines.push(format!("%{position} = load i64, ptr %{index_slot}"));
        let slot = self.temp("sf_slot");
        lines.push(format!("%{slot} = add i64 %{position}, 1"));
        let target = self.temp("sf_target");
        lines.push(format!(
            "%{target} = getelementptr inbounds i64, ptr %{buffer}, i64 %{slot}"
        ));
        lines.push(format!("store ptr %{field}, ptr %{target}"));
        let next = self.temp("sf_next");
        lines.push(format!("%{next} = add i64 %{position}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index_slot}"));
    }

    /// Emits the repr printer for one string: single quotes around the text,
    /// with the escapes CPython uses for a list of strings.
    fn str_repr(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let mut lines = vec![
            "define void @rune_print_repr(ptr %s) {".to_string(),
            "entry:".to_string(),
        ];
        let opening = self.temp("call");
        lines.push(format!("%{opening} = call i32 @putchar(i32 39)"));
        let index = self.temp("repr_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let length = self.temp("repr_length");
        lines.push(format!("%{length} = call i64 @strlen(ptr %s)"));
        let check = self.block("repr_check");
        let body = self.block("repr_body");
        let check_tab = self.block("repr_check_tab");
        let check_cr = self.block("repr_check_cr");
        let check_quote = self.block("repr_check_quote");
        let check_hex = self.block("repr_check_hex");
        let esc_n = self.block("repr_esc_n");
        let esc_t = self.block("repr_esc_t");
        let esc_r = self.block("repr_esc_r");
        let esc_q = self.block("repr_esc_q");
        let esc_hex = self.block("repr_esc_hex");
        let plain = self.block("repr_plain");
        let step = self.block("repr_step");
        let done = self.block("repr_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("repr_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let inside = self.temp("repr_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, %{length}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let pointer = self.temp("repr_pointer");
        lines.push(format!(
            "%{pointer} = getelementptr inbounds i8, ptr %s, i64 %{counter}"
        ));
        let byte = self.temp("repr_byte");
        lines.push(format!("%{byte} = load i8, ptr %{pointer}"));
        let widened = self.temp("repr_widened");
        lines.push(format!("%{widened} = zext i8 %{byte} to i32"));
        let is_newline = self.temp("repr_is_newline");
        lines.push(format!("%{is_newline} = icmp eq i32 %{widened}, 10"));
        let is_tab = self.temp("repr_is_tab");
        lines.push(format!("%{is_tab} = icmp eq i32 %{widened}, 9"));
        let is_return = self.temp("repr_is_return");
        lines.push(format!("%{is_return} = icmp eq i32 %{widened}, 13"));
        let is_quote = self.temp("repr_is_quote");
        lines.push(format!("%{is_quote} = icmp eq i32 %{widened}, 39"));
        let is_slash = self.temp("repr_is_slash");
        lines.push(format!("%{is_slash} = icmp eq i32 %{widened}, 92"));
        let needs_escape = self.temp("repr_needs_escape");
        lines.push(format!("%{needs_escape} = or i1 %{is_quote}, %{is_slash}"));
        let below_space = self.temp("repr_below_space");
        lines.push(format!("%{below_space} = icmp ult i32 %{widened}, 32"));
        let is_del = self.temp("repr_is_del");
        lines.push(format!("%{is_del} = icmp eq i32 %{widened}, 127"));
        let needs_hex = self.temp("repr_needs_hex");
        lines.push(format!("%{needs_hex} = or i1 %{below_space}, %{is_del}"));
        lines.push(format!(
            "br i1 %{is_newline}, label %{esc_n}, label %{check_tab}"
        ));
        lines.push(format!("{check_tab}:"));
        lines.push(format!(
            "br i1 %{is_tab}, label %{esc_t}, label %{check_cr}"
        ));
        lines.push(format!("{check_cr}:"));
        lines.push(format!(
            "br i1 %{is_return}, label %{esc_r}, label %{check_quote}"
        ));
        lines.push(format!("{check_quote}:"));
        lines.push(format!(
            "br i1 %{needs_escape}, label %{esc_q}, label %{check_hex}"
        ));
        lines.push(format!("{check_hex}:"));
        lines.push(format!(
            "br i1 %{needs_hex}, label %{esc_hex}, label %{plain}"
        ));
        // Named escapes: a backslash, then n, t or r.
        for (label, letter) in [(&esc_n, 110), (&esc_t, 116), (&esc_r, 114)] {
            lines.push(format!("{label}:"));
            let slash = self.temp("call");
            lines.push(format!("%{slash} = call i32 @putchar(i32 92)"));
            let letter_call = self.temp("call");
            lines.push(format!("%{letter_call} = call i32 @putchar(i32 {letter})"));
            lines.push(format!("br label %{step}"));
        }
        lines.push(format!("{esc_q}:"));
        let slash = self.temp("call");
        lines.push(format!("%{slash} = call i32 @putchar(i32 92)"));
        let escaped = self.temp("call");
        lines.push(format!("%{escaped} = call i32 @putchar(i32 %{widened})"));
        lines.push(format!("br label %{step}"));
        lines.push(format!("{esc_hex}:"));
        let slash = self.temp("call");
        lines.push(format!("%{slash} = call i32 @putchar(i32 92)"));
        let x_call = self.temp("call");
        lines.push(format!("%{x_call} = call i32 @putchar(i32 120)"));
        let high = self.temp("repr_high");
        lines.push(format!("%{high} = lshr i32 %{widened}, 4"));
        let low = self.temp("repr_low");
        lines.push(format!("%{low} = and i32 %{widened}, 15"));
        for nibble in [high, low] {
            let small = self.temp("repr_small");
            lines.push(format!("%{small} = icmp ult i32 %{nibble}, 10"));
            let shifted = self.temp("repr_shifted");
            lines.push(format!("%{shifted} = add i32 %{nibble}, 87"));
            let adjusted = self.temp("repr_adjusted");
            lines.push(format!("%{adjusted} = add i32 %{nibble}, 48"));
            let digit = self.temp("repr_digit");
            lines.push(format!(
                "%{digit} = select i1 %{small}, i32 %{adjusted}, i32 %{shifted}"
            ));
            let out = self.temp("call");
            lines.push(format!("%{out} = call i32 @putchar(i32 %{digit})"));
        }
        lines.push(format!("br label %{step}"));
        lines.push(format!("{plain}:"));
        let out = self.temp("call");
        lines.push(format!("%{out} = call i32 @putchar(i32 %{widened})"));
        lines.push(format!("br label %{step}"));
        lines.push(format!("{step}:"));
        let stepped = self.temp("repr_stepped");
        lines.push(format!("%{stepped} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{stepped}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        let closing = self.temp("call");
        lines.push(format!("%{closing} = call i32 @putchar(i32 39)"));
        lines.push("ret void".to_string());
        lines.push("}".to_string());
        lines
    }

    /// Emits the run-time `replace` helper: every non-overlapping occurrence
    /// of `%from` in `%s` becomes `%to`, left to right, in a fresh buffer.
    ///
    /// An empty `%from` is the insertion case CPython defines: `'abc'` with
    /// `'-'` becomes `-a-b-c-`, because an empty match sits between every
    /// character and at the end. The general path counts the matches first so
    /// the buffer size is exact, then copies each kept segment with `memcpy`.
    fn str_replace(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let mut lines = vec![
            "define ptr @rune_str_replace(ptr %s, ptr %from, ptr %to) {".to_string(),
            "entry:".to_string(),
        ];
        let length = self.temp("rp_len");
        lines.push(format!("%{length} = call i64 @strlen(ptr %s)"));
        let from_len = self.temp("rp_from_len");
        lines.push(format!("%{from_len} = call i64 @strlen(ptr %from)"));
        let to_len = self.temp("rp_to_len");
        lines.push(format!("%{to_len} = call i64 @strlen(ptr %to)"));
        let empty = self.temp("rp_empty");
        lines.push(format!("%{empty} = icmp eq i64 %{from_len}, 0"));
        let insert = self.block("rp_insert");
        let count = self.block("rp_count");
        lines.push(format!("br i1 %{empty}, label %{insert}, label %{count}"));
        // Insertion path: the replacement sits before every character and at
        // the end, so the buffer holds k * (n + 1) + n bytes of content.
        lines.push(format!("{insert}:"));
        let last = self.temp("rp_last");
        lines.push(format!("%{last} = add i64 %{length}, 1"));
        let pieces = self.temp("rp_pieces");
        lines.push(format!("%{pieces} = mul i64 %{to_len}, %{last}"));
        let inserted = self.temp("rp_inserted");
        lines.push(format!("%{inserted} = add i64 %{pieces}, %{length}"));
        let insert_bytes = self.temp("rp_insert_bytes");
        lines.push(format!("%{insert_bytes} = add i64 %{inserted}, 1"));
        let insert_buffer = self.temp("rp_insert_buffer");
        lines.push(format!(
            "%{insert_buffer} = call ptr @malloc(i64 %{insert_bytes})"
        ));
        let write = self.temp("rp_insert_write");
        lines.push(format!("%{write} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{write}"));
        let read = self.temp("rp_insert_read");
        lines.push(format!("%{read} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{read}"));
        let insert_test = self.block("rp_insert_test");
        let insert_body = self.block("rp_insert_body");
        let insert_tail = self.block("rp_insert_tail");
        lines.push(format!("br label %{insert_test}"));
        lines.push(format!("{insert_test}:"));
        let position = self.temp("rp_insert_i");
        lines.push(format!("%{position} = load i64, ptr %{read}"));
        let room = self.temp("rp_insert_room");
        lines.push(format!("%{room} = icmp slt i64 %{position}, %{length}"));
        lines.push(format!(
            "br i1 %{room}, label %{insert_body}, label %{insert_tail}"
        ));
        lines.push(format!("{insert_body}:"));
        self.copy_length(&mut lines, &insert_buffer, "%to", &to_len, &write);
        let source = self.temp("rp_insert_source");
        lines.push(format!(
            "%{source} = getelementptr inbounds i8, ptr %s, i64 %{position}"
        ));
        let character = self.temp("rp_insert_char");
        lines.push(format!("%{character} = load i8, ptr %{source}"));
        let target = self.temp("rp_insert_target");
        lines.push(format!(
            "%{target} = getelementptr inbounds i8, ptr %{insert_buffer}, i64 %{write}"
        ));
        lines.push(format!("store i8 %{character}, ptr %{target}"));
        let after = self.temp("rp_insert_after");
        lines.push(format!("%{after} = load i64, ptr %{write}"));
        let bumped = self.temp("rp_insert_bumped");
        lines.push(format!("%{bumped} = add i64 %{after}, 1"));
        lines.push(format!("store i64 %{bumped}, ptr %{write}"));
        let stepped = self.temp("rp_insert_step");
        lines.push(format!("%{stepped} = add i64 %{position}, 1"));
        lines.push(format!("store i64 %{stepped}, ptr %{read}"));
        lines.push(format!("br label %{insert_test}"));
        lines.push(format!("{insert_tail}:"));
        self.copy_length(&mut lines, &insert_buffer, "%to", &to_len, &write);
        let terminator = self.temp("rp_insert_end");
        lines.push(format!(
            "%{terminator} = getelementptr inbounds i8, ptr %{insert_buffer}, i64 %{inserted}"
        ));
        lines.push(format!("store i8 0, ptr %{terminator}"));
        lines.push(format!("ret ptr %{insert_buffer}"));
        // General path: count the matches so the buffer size is exact.
        lines.push(format!("{count}:"));
        let limit = self.temp("rp_limit");
        lines.push(format!("%{limit} = sub i64 %{length}, %{from_len}"));
        let matches = self.temp("rp_matches");
        lines.push(format!("%{matches} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{matches}"));
        let cursor = self.temp("rp_cursor");
        lines.push(format!("%{cursor} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{cursor}"));
        let count_test = self.block("rp_count_test");
        let count_body = self.block("rp_count_body");
        let count_hit = self.block("rp_count_hit");
        let count_done = self.block("rp_count_done");
        lines.push(format!("br label %{count_test}"));
        lines.push(format!("{count_test}:"));
        let seen = self.temp("rp_seen");
        lines.push(format!("%{seen} = load i64, ptr %{cursor}"));
        let reachable = self.temp("rp_reachable");
        lines.push(format!("%{reachable} = icmp ule i64 %{seen}, %{limit}"));
        lines.push(format!(
            "br i1 %{reachable}, label %{count_body}, label %{count_done}"
        ));
        lines.push(format!("{count_body}:"));
        let window = self.temp("rp_window");
        lines.push(format!(
            "%{window} = getelementptr inbounds i8, ptr %s, i64 %{seen}"
        ));
        let found = self.temp("rp_found");
        lines.push(format!(
            "%{found} = call ptr @strstr(ptr %{window}, ptr %from)"
        ));
        let absent = self.temp("rp_absent");
        lines.push(format!("%{absent} = icmp eq ptr %{found}, null"));
        lines.push(format!(
            "br i1 %{absent}, label %{count_done}, label %{count_hit}"
        ));
        lines.push(format!("{count_hit}:"));
        let tally = self.temp("rp_tally");
        lines.push(format!("%{tally} = load i64, ptr %{matches}"));
        let grown = self.temp("rp_grown");
        lines.push(format!("%{grown} = add i64 %{tally}, 1"));
        lines.push(format!("store i64 %{grown}, ptr %{matches}"));
        let advance = self.temp("rp_advance");
        lines.push(format!(
            "%{advance} = call i64 @rune_offset(ptr %{found}, ptr %s)"
        ));
        let past = self.temp("rp_past");
        lines.push(format!("%{past} = add i64 %{advance}, %{from_len}"));
        lines.push(format!("store i64 %{past}, ptr %{cursor}"));
        lines.push(format!("br label %{count_test}"));
        lines.push(format!("{count_done}:"));
        let total = self.temp("rp_total");
        lines.push(format!("%{total} = load i64, ptr %{matches}"));
        let shrink = self.temp("rp_shrink");
        lines.push(format!("%{shrink} = sub i64 %{to_len}, %{from_len}"));
        let grown_total = self.temp("rp_grown_total");
        lines.push(format!("%{grown_total} = mul i64 %{total}, %{shrink}"));
        let out_len = self.temp("rp_out_len");
        lines.push(format!("%{out_len} = add i64 %{length}, %{grown_total}"));
        let out_bytes = self.temp("rp_out_bytes");
        lines.push(format!("%{out_bytes} = add i64 %{out_len}, 1"));
        let buffer = self.temp("rp_buffer");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 %{out_bytes})"));
        let write_slot = self.temp("rp_write");
        lines.push(format!("%{write_slot} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{write_slot}"));
        let read_slot = self.temp("rp_read");
        lines.push(format!("%{read_slot} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{read_slot}"));
        let build_test = self.block("rp_build_test");
        let build_body = self.block("rp_build_body");
        let build_hit = self.block("rp_build_hit");
        let build_tail = self.block("rp_build_tail");
        lines.push(format!("br label %{build_test}"));
        lines.push(format!("{build_test}:"));
        let seen_again = self.temp("rp_seen_again");
        lines.push(format!("%{seen_again} = load i64, ptr %{read_slot}"));
        let reachable_again = self.temp("rp_reachable_again");
        lines.push(format!(
            "%{reachable_again} = icmp ule i64 %{seen_again}, %{limit}"
        ));
        lines.push(format!(
            "br i1 %{reachable_again}, label %{build_body}, label %{build_tail}"
        ));
        lines.push(format!("{build_body}:"));
        let window_again = self.temp("rp_window_again");
        lines.push(format!(
            "%{window_again} = getelementptr inbounds i8, ptr %s, i64 %{seen_again}"
        ));
        let found_again = self.temp("rp_found_again");
        lines.push(format!(
            "%{found_again} = call ptr @strstr(ptr %{window_again}, ptr %from)"
        ));
        let absent_again = self.temp("rp_absent_again");
        lines.push(format!(
            "%{absent_again} = icmp eq ptr %{found_again}, null"
        ));
        lines.push(format!(
            "br i1 %{absent_again}, label %{build_tail}, label %{build_hit}"
        ));
        lines.push(format!("{build_hit}:"));
        let hit_offset = self.temp("rp_hit_offset");
        lines.push(format!(
            "%{hit_offset} = call i64 @rune_offset(ptr %{found_again}, ptr %s)"
        ));
        let kept = self.temp("rp_kept");
        lines.push(format!("%{kept} = sub i64 %{hit_offset}, %{seen_again}"));
        self.copy_length(&mut lines, &buffer, &window_again, &kept, &write_slot);
        self.copy_length(&mut lines, &buffer, "%to", &to_len, &write_slot);
        let next_read = self.temp("rp_next_read");
        lines.push(format!("%{next_read} = add i64 %{hit_offset}, %{from_len}"));
        lines.push(format!("store i64 %{next_read}, ptr %{read_slot}"));
        lines.push(format!("br label %{build_test}"));
        lines.push(format!("{build_tail}:"));
        let tail_start = self.temp("rp_tail_start");
        lines.push(format!("%{tail_start} = load i64, ptr %{read_slot}"));
        let tail_length = self.temp("rp_tail_length");
        lines.push(format!("%{tail_length} = sub i64 %{length}, %{tail_start}"));
        let tail_source = self.temp("rp_tail_source");
        lines.push(format!(
            "%{tail_source} = getelementptr inbounds i8, ptr %s, i64 %{tail_start}"
        ));
        self.copy_length(&mut lines, &buffer, &tail_source, &tail_length, &write_slot);
        let end = self.temp("rp_end");
        lines.push(format!(
            "%{end} = getelementptr inbounds i8, ptr %{buffer}, i64 %{out_len}"
        ));
        lines.push(format!("store i8 0, ptr %{end}"));
        lines.push(format!("ret ptr %{buffer}"));
        lines.push("}".to_string());
        // The byte distance between two pointers in the same buffer.
        lines.push("define i64 @rune_offset(ptr %hit, ptr %base) {".to_string());
        lines.push("entry:".to_string());
        let hit_index = self.temp("ro_hit");
        lines.push(format!("%{hit_index} = ptrtoint ptr %hit to i64"));
        let base_index = self.temp("ro_base");
        lines.push(format!("%{base_index} = ptrtoint ptr %base to i64"));
        let distance = self.temp("ro_distance");
        lines.push(format!("%{distance} = sub i64 %{hit_index}, %{base_index}"));
        lines.push(format!("ret i64 %{distance}"));
        lines.push("}".to_string());
        lines
    }

    /// Copies `len` bytes from a fixed source pointer into the buffer at the
    /// write slot, then advances the slot.
    fn copy_length(
        &mut self,
        lines: &mut Vec<String>,
        buffer: &str,
        source: &str,
        len: &str,
        write: &str,
    ) {
        let target = self.temp("cp_target");
        lines.push(format!(
            "%{target} = getelementptr inbounds i8, ptr %{buffer}, i64 %{write}"
        ));
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call void @memcpy(ptr %{target}, ptr %{source}, i64 {len})"
        ));
        let current = self.temp("cp_current");
        lines.push(format!("%{current} = load i64, ptr %{write}"));
        let next = self.temp("cp_next");
        lines.push(format!("%{next} = add i64 %{current}, {len}"));
        lines.push(format!("store i64 %{next}, ptr %{write}"));
    }

    /// Lowers `string * count`: the run-time helper returns a fresh buffer.
    fn string_repeat(&mut self, lines: &mut Vec<String>, pointer: &str, count: &str) -> CgValue {
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call ptr @rune_str_repeat(ptr {pointer}, i64 {count})"
        ));
        CgValue::StrPtr(format!("%{call}"))
    }

    /// The native pointer of a string value, or `None` for any other value.
    /// Allocates the two exception slots every function carries: the integer
    /// the current `raise` holds and the heap object a handler can bind.
    fn begin_exception_slots(&mut self, lines: &mut Vec<String>) {
        let exc_slot = self.temp("exc_slot");
        lines.push(format!("%{exc_slot} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{exc_slot}"));
        self.exception_slot = Some(format!("%{exc_slot}"));
        let object_slot = self.temp("exc_object");
        lines.push(format!("%{object_slot} = alloca ptr"));
        lines.push(format!("store ptr null, ptr %{object_slot}"));
        self.exception_object_slot = Some(format!("%{object_slot}"));
    }

    /// The builtin exception names the compiled path can raise. A name outside
    /// this set declines, because the fallback owns its behaviour.
    const BUILTIN_EXCEPTIONS: &'static [&'static str] = &[
        "Exception",
        "ValueError",
        "TypeError",
        "RuntimeError",
        "NameError",
        "KeyError",
        "IndexError",
        "AttributeError",
        "ZeroDivisionError",
        "AssertionError",
        "FileNotFoundError",
        "StopIteration",
    ];

    /// The exception type and message of a `raise` argument, when the argument
    /// is a builtin exception built from one string. Anything else returns
    /// `None` and the source declines.
    fn raised_exception(expression: &Expr) -> Option<(String, String)> {
        let Expr::Call { name, args } = expression else {
            return None;
        };
        if !Self::BUILTIN_EXCEPTIONS.contains(&name.as_str()) {
            return None;
        }
        let [argument] = args.as_slice() else {
            return None;
        };
        if argument.name.is_some() {
            return None;
        }
        match &argument.value {
            Expr::String(message) => Some((name.clone(), message.clone())),
            _ => None,
        }
    }

    /// Emits the heap exception object helpers of the stage 1 runtime: a
    /// reference counted object holding the type name, the message and a null
    /// traceback, plus the release that frees it once the last reference goes.
    fn exception_runtime(&mut self) -> Vec<String> {
        let mut lines = vec![
            "define ptr @rune_exc_new(ptr %type_name, ptr %message) {".to_string(),
            "entry:".to_string(),
        ];
        let object = self.temp("exc_new");
        // Reference count, kind tag (5 is the exception kind), type name,
        // message and traceback slot.
        lines.push(format!("%{object} = call ptr @malloc(i64 40)"));
        lines.push(format!("store i64 1, ptr %{object}"));
        let kind = self.temp("exc_kind");
        lines.push(format!(
            "%{kind} = getelementptr inbounds i8, ptr %{object}, i64 8"
        ));
        lines.push(format!("store i8 5, ptr %{kind}"));
        let type_slot = self.temp("exc_type_slot");
        lines.push(format!(
            "%{type_slot} = getelementptr inbounds i8, ptr %{object}, i64 16"
        ));
        lines.push(format!("store ptr %type_name, ptr %{type_slot}"));
        let message_slot = self.temp("exc_message_slot");
        lines.push(format!(
            "%{message_slot} = getelementptr inbounds i8, ptr %{object}, i64 24"
        ));
        lines.push(format!("store ptr %message, ptr %{message_slot}"));
        let traceback_slot = self.temp("exc_traceback_slot");
        lines.push(format!(
            "%{traceback_slot} = getelementptr inbounds i8, ptr %{object}, i64 32"
        ));
        lines.push(format!("store ptr null, ptr %{traceback_slot}"));
        lines.push(format!("ret ptr %{object}"));
        lines.push("}".to_string());
        lines.push("define void @rune_exc_free(ptr %object) {".to_string());
        lines.push("entry:".to_string());
        let absent = self.temp("exc_absent");
        lines.push(format!("%{absent} = icmp eq ptr %object, null"));
        let release = self.block("exc_release");
        let finished = self.block("exc_finished");
        lines.push(format!(
            "br i1 %{absent}, label %{finished}, label %{release}"
        ));
        lines.push(format!("{release}:"));
        let count_slot = self.temp("exc_count_slot");
        lines.push(format!(
            "%{count_slot} = getelementptr inbounds i8, ptr %object, i64 0"
        ));
        let count = self.temp("exc_count");
        lines.push(format!("%{count} = load i64, ptr %{count_slot}"));
        let spent = self.temp("exc_spent");
        lines.push(format!("%{spent} = sub i64 %{count}, 1"));
        lines.push(format!("store i64 %{spent}, ptr %{count_slot}"));
        let empty = self.temp("exc_empty");
        lines.push(format!("%{empty} = icmp eq i64 %{spent}, 0"));
        let freed = self.block("exc_freed");
        lines.push(format!("br i1 %{empty}, label %{freed}, label %{finished}"));
        lines.push(format!("{freed}:"));
        lines.push("call void @free(ptr %object)".to_string());
        lines.push(format!("br label %{finished}"));
        lines.push(format!("{finished}:"));
        lines.push("ret void".to_string());
        lines.push("}".to_string());
        lines
    }

    /// The integer a finite float rounds half to even to, or `None` when that
    /// integer does not fit an i64.
    fn rounded_i64(value: f64) -> Option<i64> {
        if !value.is_finite() {
            return None;
        }
        let rounded = value.round_ties_even();
        if rounded < -9223372036854775808.0 || rounded >= 9223372036854775808.0 {
            return None;
        }
        Some(rounded as i64)
    }

    /// The integer a decimal string literal stands for, or `None` when the
    /// text holds anything else.
    ///
    /// Only a sign followed by digits counts. Python also reads whitespace,
    /// underscores and a `0x` prefix there, and each of those needs a rule the
    /// fold does not have, so the text declines and the fallback computes it.
    fn plain_decimal(text: &str) -> Option<i64> {
        let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        text.parse::<i64>().ok()
    }

    /// The native pointer of a string value, or `None` for any other value.
    fn string_pointer_of(value: &CgValue) -> Option<String> {
        match value {
            CgValue::Str(global) => Some(format!("@{global}")),
            CgValue::StrPtr(pointer) => Some(pointer.clone()),
            _ => None,
        }
    }

    /// The integer operand of a value, or `None` for anything else. A bool is
    /// deliberately not an integer operand here: CPython reads `True` as `1`,
    /// and the compiled path declines rather than blur the two.
    fn int_operand_of(value: &CgValue) -> Option<String> {
        match value {
            CgValue::Int(operand) => Some(operand.clone()),
            _ => None,
        }
    }

    /// Emits the run-time string repetition helper: `%s` copied `%n` times
    /// into a fresh buffer.
    ///
    /// A count below one yields the empty string, which is what CPython
    /// returns. The length is checked for wrap-around before the allocation,
    /// because a wrapped size would hand back a short buffer holding a
    /// truncated string; an absurd count reports the OverflowError CPython
    /// raises instead.
    fn str_repeat(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let mut lines = vec![
            "define ptr @rune_str_repeat(ptr %s, i64 %n) {".to_string(),
            "entry:".to_string(),
        ];
        let nothing = self.temp("sr_nothing");
        lines.push(format!("%{nothing} = icmp slt i64 %n, 1"));
        let empty = self.block("sr_empty");
        let sized = self.block("sr_sized");
        lines.push(format!("br i1 %{nothing}, label %{empty}, label %{sized}"));
        lines.push(format!("{empty}:"));
        let empty_buffer = self.temp("sr_empty_buffer");
        lines.push(format!("%{empty_buffer} = call ptr @malloc(i64 1)"));
        lines.push(format!("store i8 0, ptr %{empty_buffer}"));
        lines.push(format!("ret ptr %{empty_buffer}"));
        lines.push(format!("{sized}:"));
        let length = self.temp("sr_length");
        lines.push(format!("%{length} = call i64 @strlen(ptr %s)"));
        let total = self.temp("sr_total");
        lines.push(format!("%{total} = mul i64 %n, %{length}"));
        let quotient = self.temp("sr_quotient");
        lines.push(format!("%{quotient} = sdiv i64 %{total}, %n"));
        let wrapped = self.temp("sr_wrapped");
        lines.push(format!("%{wrapped} = icmp ne i64 %{quotient}, %{length}"));
        let too_big = self.block("sr_too_big");
        let allocate = self.block("sr_allocate");
        lines.push(format!(
            "br i1 %{wrapped}, label %{too_big}, label %{allocate}"
        ));
        lines.push(format!("{too_big}:"));
        let message =
            self.string_global("OverflowError: cannot fit 'int' into an index-sized integer\n");
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call i32 (ptr, ...) @printf(ptr @{message})"
        ));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
        lines.push(format!("{allocate}:"));
        let bytes = self.temp("sr_bytes");
        lines.push(format!("%{bytes} = add i64 %{total}, 1"));
        let buffer = self.temp("sr_buffer");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 %{bytes})"));
        // A count that fits an integer can still ask for more memory than the
        // host has. CPython raises MemoryError there, so the helper reports
        // the same error instead of copying into a null buffer.
        let exhausted = self.temp("sr_exhausted");
        lines.push(format!("%{exhausted} = icmp eq ptr %{buffer}, null"));
        let memory_error = self.block("sr_memory_error");
        let copied = self.block("sr_copied");
        lines.push(format!(
            "br i1 %{exhausted}, label %{memory_error}, label %{copied}"
        ));
        lines.push(format!("{memory_error}:"));
        let failure = self.string_global("MemoryError\n");
        let failure_call = self.temp("call");
        lines.push(format!(
            "%{failure_call} = call i32 (ptr, ...) @printf(ptr @{failure})"
        ));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
        lines.push(format!("{copied}:"));
        let index = self.temp("sr_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let check = self.block("sr_check");
        let body = self.block("sr_body");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("sr_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let room = self.temp("sr_room");
        lines.push(format!("%{room} = icmp slt i64 %{counter}, %n"));
        let done = self.block("sr_done");
        lines.push(format!("br i1 %{room}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let offset = self.temp("sr_offset");
        lines.push(format!("%{offset} = mul i64 %{counter}, %{length}"));
        let target = self.temp("sr_target");
        lines.push(format!(
            "%{target} = getelementptr inbounds i8, ptr %{buffer}, i64 %{offset}"
        ));
        // A void call carries no result, so it takes no name.
        lines.push(format!(
            "call void @memcpy(ptr %{target}, ptr %s, i64 %{length})"
        ));
        let stepped = self.temp("sr_stepped");
        lines.push(format!("%{stepped} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{stepped}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        let terminator = self.temp("sr_terminator");
        lines.push(format!(
            "%{terminator} = getelementptr inbounds i8, ptr %{buffer}, i64 %{total}"
        ));
        lines.push(format!("store i8 0, ptr %{terminator}"));
        lines.push(format!("ret ptr %{buffer}"));
        lines.push("}".to_string());
        lines
    }

    /// Evaluates a string expression and returns the native pointer a
    /// run-time helper takes, or `None` when it is not a string.
    fn string_operand(
        &mut self,
        lines: &mut Vec<String>,
        expression: &Expr,
        env: &mut Env,
    ) -> Option<String> {
        match self.expression(lines, expression, env) {
            CgValue::Str(global) => Some(format!("@{global}")),
            CgValue::StrPtr(pointer) => Some(pointer),
            _ => None,
        }
    }

    /// Lowers `find`: the index of the first occurrence, or -1.
    ///
    /// CPython counts characters, not bytes, so a byte offset is not the
    /// answer once the subject holds a multi-byte character. `strstr` finds
    /// the substring at the byte level; the walk then counts the bytes that
    /// are not UTF-8 continuation bytes before that offset, which is exactly
    /// the number of characters ahead of it. A null result becomes -1 through
    /// `select`, so the raw difference of a null pointer never reaches the
    /// result.
    fn str_find(&mut self, lines: &mut Vec<String>, subject: &str, needle: &str) -> CgValue {
        let found = self.temp("sf_found");
        lines.push(format!(
            "%{found} = call ptr @strstr(ptr {subject}, ptr {needle})"
        ));
        let missing = self.temp("sf_missing");
        lines.push(format!("%{missing} = icmp eq ptr %{found}, null"));
        let subject_start = self.temp("sf_subject");
        lines.push(format!("%{subject_start} = ptrtoint ptr {subject} to i64"));
        let found_start = self.temp("sf_needle_at");
        lines.push(format!("%{found_start} = ptrtoint ptr %{found} to i64"));
        let offset = self.temp("sf_offset");
        lines.push(format!(
            "%{offset} = sub i64 %{found_start}, %{subject_start}"
        ));
        let index = self.temp("sf_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let position = self.temp("sf_position");
        lines.push(format!("%{position} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{position}"));
        let check = self.block("sf_check");
        let body = self.block("sf_body");
        let step = self.block("sf_step");
        let done = self.block("sf_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("sf_counter");
        lines.push(format!("%{counter} = load i64, ptr %{position}"));
        let inside = self.temp("sf_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, %{offset}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let pointer = self.temp("sf_pointer");
        lines.push(format!(
            "%{pointer} = getelementptr inbounds i8, ptr {subject}, i64 %{counter}"
        ));
        let character = self.temp("sf_character");
        lines.push(format!("%{character} = load i8, ptr %{pointer}"));
        let widened = self.temp("sf_widened");
        lines.push(format!("%{widened} = zext i8 %{character} to i64"));
        let masked = self.temp("sf_masked");
        lines.push(format!("%{masked} = and i64 %{widened}, 192"));
        // A UTF-8 continuation byte carries the 10 prefix.
        let continuation = self.temp("sf_continuation");
        lines.push(format!("%{continuation} = icmp eq i64 %{masked}, 128"));
        let leads = self.temp("sf_leads");
        lines.push(format!("%{leads} = xor i1 %{continuation}, true"));
        let bump = self.temp("sf_bump");
        lines.push(format!("%{bump} = zext i1 %{leads} to i64"));
        let counted = self.temp("sf_counted");
        lines.push(format!("%{counted} = load i64, ptr %{index}"));
        let total = self.temp("sf_total");
        lines.push(format!("%{total} = add i64 %{counted}, %{bump}"));
        lines.push(format!("store i64 %{total}, ptr %{index}"));
        lines.push(format!("{step}:"));
        let next = self.temp("sf_next");
        lines.push(format!("%{next} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{position}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        let counted_index = self.temp("sf_counted_index");
        lines.push(format!("%{counted_index} = load i64, ptr %{index}"));
        let result = self.temp("sf_result");
        lines.push(format!(
            "%{result} = select i1 %{missing}, i64 -1, i64 %{counted_index}"
        ));
        CgValue::Int(format!("%{result}"))
    }

    /// Lowers `left + right` over two plain int or bool lists.
    ///
    /// The result is a fresh buffer: the header holds the combined count and
    /// the two element runs follow, so neither source list is touched.
    fn list_concat(
        &mut self,
        lines: &mut Vec<String>,
        left: &str,
        left_len: usize,
        right: &str,
        right_len: usize,
        bools: bool,
    ) -> CgValue {
        let total = left_len + right_len;
        let out = self.temp("lcat_out");
        lines.push(format!(
            "%{out} = call ptr @malloc(i64 {})",
            (total + 1) * 8
        ));
        let header = self.temp("lcat_header");
        lines.push(format!(
            "%{header} = getelementptr inbounds i64, ptr %{out}, i64 0"
        ));
        lines.push(format!("store i64 {total}, ptr %{header}"));
        // The first run keeps its offsets, the second shifts past it.
        for (source, offset) in [(left, 1usize), (right, left_len + 1)] {
            let index = self.temp("lcat_index");
            lines.push(format!("%{index} = alloca i64"));
            lines.push(format!("store i64 0, ptr %{index}"));
            let check = self.block("lcat_check");
            let body = self.block("lcat_body");
            let done = self.block("lcat_done");
            lines.push(format!("br label %{check}"));
            lines.push(format!("{check}:"));
            let counter = self.temp("lcat_counter");
            lines.push(format!("%{counter} = load i64, ptr %{index}"));
            let length = if offset == 1 { left_len } else { right_len };
            let inside = self.temp("lcat_inside");
            lines.push(format!("%{inside} = icmp slt i64 %{counter}, {length}"));
            lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
            lines.push(format!("{body}:"));
            let from = self.temp("lcat_from");
            lines.push(format!(
                "%{from} = getelementptr inbounds i64, ptr %{source}, i64 %{counter}"
            ));
            // Source index 0 holds the count, so element i lives at i + 1.
            let shifted = self.temp("lcat_shifted");
            lines.push(format!("%{shifted} = add i64 %{counter}, 1"));
            let from_slot = self.temp("lcat_from_slot");
            lines.push(format!("%{from_slot} = add i64 %{shifted}, 0"));
            let value = self.temp("lcat_value");
            lines.push(format!("%{value} = load i64, ptr %{from_slot}"));
            let to = self.temp("lcat_to");
            let destination = self.temp("lcat_destination");
            lines.push(format!("%{destination} = add i64 %{counter}, {offset}"));
            lines.push(format!(
                "%{to} = getelementptr inbounds i64, ptr %{out}, i64 %{destination}"
            ));
            lines.push(format!("store i64 %{value}, ptr %{to}"));
            let stepped = self.temp("lcat_stepped");
            lines.push(format!("%{stepped} = add i64 %{counter}, 1"));
            lines.push(format!("store i64 %{stepped}, ptr %{index}"));
            lines.push(format!("br label %{check}"));
            lines.push(format!("{done}:"));
        }
        CgValue::IntList {
            ptr: out,
            len: total,
            element: None,
            bools,
        }
    }

    /// Lowers `key in dict`: whether the dict holds `key`.
    ///
    /// Only the keys are compared, which is what CPython does; the values sit
    /// one slot after each key in the flat array, so the scan reads index
    /// `2i + 1` and stops at the first match.
    fn dict_contains(&mut self, lines: &mut Vec<String>, ptr: &str, key: &str) -> CgValue {
        let count = self.temp("dmem_count");
        lines.push(format!("%{count} = load i64, ptr %{ptr}"));
        let index = self.temp("dmem_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let found = self.temp("dmem_found");
        lines.push(format!("%{found} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{found}"));
        let check = self.block("dmem_check");
        let body = self.block("dmem_body");
        let hit = self.block("dmem_hit");
        let step = self.block("dmem_step");
        let done = self.block("dmem_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("dmem_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let inside = self.temp("dmem_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, %{count}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let doubled = self.temp("dmem_doubled");
        lines.push(format!("%{doubled} = mul i64 %{counter}, 2"));
        let key_slot = self.temp("dmem_key_slot");
        lines.push(format!("%{key_slot} = add i64 %{doubled}, 1"));
        let key_gep = self.temp("dmem_key_gep");
        lines.push(format!(
            "%{key_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{key_slot}"
        ));
        let stored = self.temp("dmem_stored");
        lines.push(format!("%{stored} = load i64, ptr %{key_gep}"));
        let equal = self.temp("dmem_equal");
        lines.push(format!("%{equal} = icmp eq i64 %{stored}, {key}"));
        lines.push(format!("br i1 %{equal}, label %{hit}, label %{step}"));
        lines.push(format!("{hit}:"));
        lines.push(format!("store i64 1, ptr %{found}"));
        lines.push(format!("br label %{done}"));
        lines.push(format!("{step}:"));
        let next = self.temp("dmem_next");
        lines.push(format!("%{next} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        let answer = self.temp("dmem_answer");
        lines.push(format!("%{answer} = load i64, ptr %{found}"));
        CgValue::Int(format!("%{answer}"))
    }

    /// Prints a list or tuple of plain inner lists and tuples.
    ///
    /// Each inner shape was recorded when the outer literal (or a `zip`
    /// materialization) was built, because at run time only the inner
    /// pointers survive. An inner shape that was not recorded declines at
    /// the call site instead of printing pointer bits as integers.
    fn print_nested(
        &mut self,
        lines: &mut Vec<String>,
        ptr: &str,
        len: usize,
        shapes: &[(char, bool)],
        open: char,
    ) {
        let open_global = self.string_global(&open.to_string());
        let close_global = self.string_global(if open == '(' { ")" } else { "]" });
        let comma = self.string_global(", ");
        self.print_text(lines, &open_global);
        for (index, (inner_open, inner_bools)) in shapes.iter().enumerate() {
            if index > 0 {
                self.print_text(lines, &comma);
            }
            let slot = self.temp("pn_slot");
            lines.push(format!(
                "%{slot} = getelementptr inbounds i64, ptr {ptr}, i64 {}",
                index + 1
            ));
            let raw = self.temp("pn_raw");
            lines.push(format!("%{raw} = load i64, ptr %{slot}"));
            let inner = self.temp("pn_inner");
            lines.push(format!("%{inner} = inttoptr i64 %{raw} to ptr"));
            let count = self.temp("pn_count");
            lines.push(format!("%{count} = load i64, ptr %{inner}"));
            self.print_int_list(
                lines,
                &format!("%{inner}"),
                &format!("%{count}"),
                *inner_bools,
                *inner_open,
            );
        }
        if open == '(' && len == 1 {
            let trailing = self.string_global(",");
            self.print_text(lines, &trailing);
        }
        self.print_text(lines, &close_global);
    }

    /// Prints a run-time list of strings as `['a', 'b']`.
    ///
    /// The count lives at index 0 and each slot holds a field pointer; the
    /// repr helper writes the quotes and escapes for each field.
    fn print_str_list(&mut self, lines: &mut Vec<String>, pointer: &str) {
        self.repr_used = true;
        let open = self.string_global("[");
        let close = self.string_global("]");
        let comma = self.string_global(", ");
        self.print_text(lines, &open);
        let count = self.temp("ps_count");
        lines.push(format!("%{count} = load i64, ptr {pointer}"));
        let index = self.temp("ps_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let check = self.block("ps_check");
        let body = self.block("ps_body");
        let sep = self.block("ps_sep");
        let no_sep = self.block("ps_nosep");
        let step = self.block("ps_step");
        let done = self.block("ps_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("ps_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let inside = self.temp("ps_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, %{count}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let first = self.temp("ps_first");
        lines.push(format!("%{first} = icmp eq i64 %{counter}, 0"));
        lines.push(format!("br i1 %{first}, label %{no_sep}, label %{sep}"));
        lines.push(format!("{sep}:"));
        self.print_text(lines, &comma);
        lines.push(format!("br label %{no_sep}"));
        lines.push(format!("{no_sep}:"));
        let slot = self.temp("ps_slot");
        lines.push(format!("%{slot} = add i64 %{counter}, 1"));
        let gep = self.temp("ps_gep");
        lines.push(format!(
            "%{gep} = getelementptr inbounds i64, ptr {pointer}, i64 %{slot}"
        ));
        let field = self.temp("ps_field");
        lines.push(format!("%{field} = load ptr, ptr %{gep}"));
        lines.push(format!("call void @rune_print_repr(ptr %{field})"));
        lines.push(format!("br label %{step}"));
        lines.push(format!("{step}:"));
        let next = self.temp("ps_next");
        lines.push(format!("%{next} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        self.print_text(lines, &close);
    }

    /// Prints a flat int dict as `{key: value, ...}`.
    ///
    /// The array holds key and value pairs in insertion order, so the walk
    /// prints them in the order CPython prints them, and the braces are two
    /// more strings around the run. An empty dict prints `{}`.
    fn print_dict(&mut self, lines: &mut Vec<String>, ptr: &str, len: usize) {
        let open = self.string_global("{");
        let close = self.string_global("}");
        let colon = self.string_global(": ");
        let comma = self.string_global(", ");
        self.print_text(lines, &open);
        let index = self.temp("pd_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let check = self.block("pd_check");
        let body = self.block("pd_body");
        let sep = self.block("pd_sep");
        let no_sep = self.block("pd_nosep");
        let step = self.block("pd_step");
        let done = self.block("pd_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("pd_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let inside = self.temp("pd_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, {len}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let first = self.temp("pd_first");
        lines.push(format!("%{first} = icmp eq i64 %{counter}, 0"));
        lines.push(format!("br i1 %{first}, label %{no_sep}, label %{sep}"));
        lines.push(format!("{sep}:"));
        self.print_text(lines, &comma);
        lines.push(format!("br label %{no_sep}"));
        lines.push(format!("{no_sep}:"));
        let doubled = self.temp("pd_doubled");
        lines.push(format!("%{doubled} = mul i64 %{counter}, 2"));
        for (offset, name) in [(1usize, "key"), (2, "value")] {
            let slot = self.temp("pd_{name}_slot");
            lines.push(format!("%{slot} = add i64 %{doubled}, {offset}"));
            let gep = self.temp("pd_{name}_gep");
            lines.push(format!(
                "%{gep} = getelementptr inbounds i64, ptr {ptr}, i64 %{slot}"
            ));
            let loaded = self.temp("pd_{name}");
            lines.push(format!("%{loaded} = load i64, ptr %{gep}"));
            let call = self.temp("call");
            lines.push(format!(
                "%{call} = call i32 (ptr, ...) @printf(ptr @rune_fmt_raw, i64 %{loaded})"
            ));
            if name == "key" {
                self.print_text(lines, &colon);
            }
        }
        let next = self.temp("pd_next");
        lines.push(format!("%{next} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        self.print_text(lines, &close);
    }

    /// Lowers `list.reverse()`: swap the outermost elements inward.
    ///
    /// Index 0 of the buffer holds the count, so the elements live at index 1
    /// through `len` and the walk swaps those, stopping when the ends cross.
    /// An empty or one-element list takes no swap and still returns None.
    fn list_reverse(&mut self, lines: &mut Vec<String>, ptr: &str, len: &str) -> CgValue {
        let low = self.temp("lrev_low");
        lines.push(format!("%{low} = alloca i64"));
        lines.push(format!("store i64 1, ptr %{low}"));
        let high = self.temp("lrev_high");
        lines.push(format!("%{high} = alloca i64"));
        lines.push(format!("store i64 {len}, ptr %{high}"));
        let test_label = self.block("lrev_test");
        let body_label = self.block("lrev_body");
        let done_label = self.block("lrev_done");
        lines.push(format!("br label %{test_label}"));
        lines.push(format!("{test_label}:"));
        let low_value = self.temp("lrev_low_value");
        lines.push(format!("%{low_value} = load i64, ptr %{low}"));
        let high_value = self.temp("lrev_high_value");
        lines.push(format!("%{high_value} = load i64, ptr %{high}"));
        let crossed = self.temp("lrev_crossed");
        lines.push(format!(
            "%{crossed} = icmp uge i64 %{low_value}, %{high_value}"
        ));
        lines.push(format!(
            "br i1 %{crossed}, label %{done_label}, label %{body_label}"
        ));
        lines.push(format!("{body_label}:"));
        let low_gep = self.temp("lrev_low_gep");
        lines.push(format!(
            "%{low_gep} = getelementptr inbounds i64, ptr {ptr}, i64 %{low_value}"
        ));
        let high_gep = self.temp("lrev_high_gep");
        lines.push(format!(
            "%{high_gep} = getelementptr inbounds i64, ptr {ptr}, i64 %{high_value}"
        ));
        let left = self.temp("lrev_left");
        lines.push(format!("%{left} = load i64, ptr %{low_gep}"));
        let right = self.temp("lrev_right");
        lines.push(format!("%{right} = load i64, ptr %{high_gep}"));
        lines.push(format!("store i64 %{right}, ptr %{low_gep}"));
        lines.push(format!("store i64 %{left}, ptr %{high_gep}"));
        let next_low = self.temp("lrev_next_low");
        lines.push(format!("%{next_low} = add i64 %{low_value}, 1"));
        lines.push(format!("store i64 %{next_low}, ptr %{low}"));
        let next_high = self.temp("lrev_next_high");
        lines.push(format!("%{next_high} = sub i64 %{high_value}, 1"));
        lines.push(format!("store i64 %{next_high}, ptr %{high}"));
        lines.push(format!("br label %{test_label}"));
        lines.push(format!("{done_label}:"));
        CgValue::None
    }

    /// Collects the target names of every `name.append(...)` call in a body.
    ///
    /// A missed call only makes that append decline, never miscompile: the
    /// variable then follows the straight-line path, which refuses to grow
    /// inside a loop.
    fn collect_append_names(statements: &[Stmt]) -> std::collections::HashSet<String> {
        fn expr(expression: &Expr, names: &mut std::collections::HashSet<String>) {
            match expression {
                Expr::MethodCall { object, name, args } => {
                    if name == "append" {
                        if let Expr::Name(base) = &**object {
                            names.insert(base.clone());
                        }
                    }
                    expr(object, names);
                    for argument in args {
                        expr(&argument.value, names);
                    }
                }
                Expr::Call { args, .. } => {
                    for argument in args {
                        expr(&argument.value, names);
                    }
                }
                Expr::Binary { left, right, .. }
                | Expr::And { left, right }
                | Expr::Or { left, right } => {
                    expr(left, names);
                    expr(right, names);
                }
                Expr::Conditional {
                    condition,
                    then_value,
                    else_value,
                } => {
                    expr(condition, names);
                    expr(then_value, names);
                    expr(else_value, names);
                }
                Expr::Not(inner) | Expr::Neg(inner) => expr(inner, names),
                Expr::List(items) | Expr::Tuple(items) | Expr::Set(items) => {
                    for item in items {
                        expr(item, names);
                    }
                }
                Expr::Dict(entries) => {
                    for (key, value) in entries {
                        expr(key, names);
                        expr(value, names);
                    }
                }
                Expr::ListComp { element, clauses }
                | Expr::SetComp { element, clauses }
                | Expr::GenExpr { element, clauses } => {
                    expr(element, names);
                    for clause in clauses {
                        expr(&clause.iterable, names);
                        for condition in &clause.condition {
                            expr(condition, names);
                        }
                    }
                }
                Expr::DictComp {
                    key,
                    value,
                    clauses,
                } => {
                    expr(key, names);
                    expr(value, names);
                    for clause in clauses {
                        expr(&clause.iterable, names);
                        for condition in &clause.condition {
                            expr(condition, names);
                        }
                    }
                }
                Expr::Attribute { value, .. } => expr(value, names),
                Expr::Subscript { value, index } => {
                    expr(value, names);
                    expr(index, names);
                }
                Expr::Slice { start, stop, step } => {
                    for part in [start, stop, step].into_iter().flatten() {
                        expr(part, names);
                    }
                }
                Expr::FString(parts) => {
                    for part in parts {
                        if let crate::ast::FStringPart::Value { expression, .. } = part {
                            expr(expression, names);
                        }
                    }
                }
                Expr::Named { value, .. } => expr(value, names),
                _ => {}
            }
        }
        fn body(statements: &[Stmt], names: &mut std::collections::HashSet<String>) {
            for statement in statements {
                match statement {
                    Stmt::If {
                        condition,
                        then_body,
                        else_body,
                    } => {
                        expr(condition, names);
                        body(then_body, names);
                        body(else_body, names);
                    }
                    Stmt::For {
                        iterable,
                        body: inner,
                        else_body,
                        ..
                    }
                    | Stmt::While {
                        condition: iterable,
                        body: inner,
                        else_body,
                    } => {
                        expr(iterable, names);
                        body(inner, names);
                        body(else_body, names);
                    }
                    Stmt::Return(value) | Stmt::Expr(value) => expr(value, names),
                    Stmt::Assign { value, .. } => expr(value, names),
                    Stmt::AugAssign { value, .. } => expr(value, names),
                    Stmt::AugAssignTarget { target, value, .. } => {
                        expr(target, names);
                        expr(value, names);
                    }
                    Stmt::AssignTargets { targets, value } => {
                        expr(value, names);
                        for target in targets {
                            expr(target, names);
                        }
                    }
                    Stmt::SetSubscript { index, value, .. } => {
                        expr(index, names);
                        expr(value, names);
                    }
                    Stmt::SetAttribute { value, .. } => expr(value, names),
                    Stmt::Try {
                        body: inner,
                        handlers,
                        else_body,
                        finally_body,
                    } => {
                        body(inner, names);
                        for handler in handlers {
                            body(&handler.body, names);
                        }
                        body(else_body, names);
                        body(finally_body, names);
                    }
                    Stmt::Raise(Some(value), _) => expr(value, names),
                    Stmt::Assert { condition, message } => {
                        expr(condition, names);
                        if let Some(message) = message {
                            expr(message, names);
                        }
                    }
                    Stmt::With { items, body: inner } => {
                        for (value, _) in items {
                            expr(value, names);
                        }
                        body(inner, names);
                    }
                    Stmt::FunctionDef(_) => {}
                    _ => {}
                }
            }
        }
        let mut names = std::collections::HashSet::new();
        body(statements, &mut names);
        names
    }

    /// Loads the current buffer pointer from a list slot.
    fn slot_buffer(&mut self, lines: &mut Vec<String>, slot: &str) -> String {
        let buffer = self.temp("slot_buffer");
        lines.push(format!("%{buffer} = load ptr, ptr {slot}"));
        buffer
    }

    /// Lowers the store behind `list.append(value)` and returns the register
    /// holding the (possibly grown) buffer.
    ///
    /// The count sits at index 0 and the capacity in the word just below it,
    /// so nothing else about the layout moves. A full buffer doubles through
    /// `realloc`; the caller guarantees no other copy of the old pointer is
    /// kept anywhere (no loop, no container, no field), because a moved
    /// buffer would strand every copy. The current pointer travels through a
    /// stack slot so the grow branch can replace it, the same way the other
    /// loops carry their counters.
    fn list_append(&mut self, lines: &mut Vec<String>, ptr: &str, value: &str) -> String {
        let slot = self.temp("lapp_ptr");
        lines.push(format!("%{slot} = alloca ptr"));
        lines.push(format!("store ptr %{ptr}, ptr %{slot}"));
        let current = self.temp("lapp_current");
        lines.push(format!("%{current} = load ptr, ptr %{slot}"));
        let count = self.temp("lapp_count");
        lines.push(format!("%{count} = load i64, ptr %{current}"));
        let cap_gep = self.temp("lapp_cap_gep");
        lines.push(format!(
            "%{cap_gep} = getelementptr inbounds i64, ptr %{current}, i64 -1"
        ));
        let capacity = self.temp("lapp_capacity");
        lines.push(format!("%{capacity} = load i64, ptr %{cap_gep}"));
        let full = self.temp("lapp_full");
        lines.push(format!("%{full} = icmp sge i64 %{count}, %{capacity}"));
        let grow = self.block("lapp_grow");
        let merge = self.block("lapp_merge");
        lines.push(format!("br i1 %{full}, label %{grow}, label %{merge}"));
        lines.push(format!("{grow}:"));
        let doubled = self.temp("lapp_doubled");
        lines.push(format!("%{doubled} = mul i64 %{capacity}, 2"));
        let no_room = self.temp("lapp_no_room");
        lines.push(format!("%{no_room} = icmp eq i64 %{capacity}, 0"));
        let new_capacity = self.temp("lapp_new_capacity");
        lines.push(format!(
            "%{new_capacity} = select i1 %{no_room}, i64 8, i64 %{doubled}"
        ));
        let base = self.temp("lapp_base");
        lines.push(format!(
            "%{base} = getelementptr inbounds i64, ptr %{current}, i64 -1"
        ));
        let words = self.temp("lapp_words");
        lines.push(format!("%{words} = add i64 %{new_capacity}, 2"));
        let bytes = self.temp("lapp_bytes");
        lines.push(format!("%{bytes} = mul i64 %{words}, 8"));
        let new_base = self.temp("lapp_new_base");
        lines.push(format!(
            "%{new_base} = call ptr @realloc(ptr %{base}, i64 %{bytes})"
        ));
        let exhausted = self.temp("lapp_exhausted");
        lines.push(format!("%{exhausted} = icmp eq ptr %{new_base}, null"));
        let failure = self.block("lapp_failure");
        let grown = self.block("lapp_grown");
        lines.push(format!(
            "br i1 %{exhausted}, label %{failure}, label %{grown}"
        ));
        lines.push(format!("{failure}:"));
        let message = self.string_global("MemoryError\n");
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call i32 (ptr, ...) @printf(ptr @{message})"
        ));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
        lines.push(format!("{grown}:"));
        let new_ptr = self.temp("lapp_new_ptr");
        lines.push(format!(
            "%{new_ptr} = getelementptr inbounds i64, ptr %{new_base}, i64 1"
        ));
        let new_cap_gep = self.temp("lapp_new_cap_gep");
        lines.push(format!(
            "%{new_cap_gep} = getelementptr inbounds i64, ptr %{new_ptr}, i64 -1"
        ));
        lines.push(format!("store i64 %{new_capacity}, ptr %{new_cap_gep}"));
        lines.push(format!("store ptr %{new_ptr}, ptr %{slot}"));
        lines.push(format!("br label %{merge}"));
        lines.push(format!("{merge}:"));
        let buffer = self.temp("lapp_buffer");
        lines.push(format!("%{buffer} = load ptr, ptr %{slot}"));
        let index = self.temp("lapp_index");
        lines.push(format!("%{index} = add i64 %{count}, 1"));
        let target = self.temp("lapp_target");
        lines.push(format!(
            "%{target} = getelementptr inbounds i64, ptr %{buffer}, i64 %{index}"
        ));
        lines.push(format!("store i64 {value}, ptr %{target}"));
        let header = self.temp("lapp_header");
        lines.push(format!(
            "%{header} = getelementptr inbounds i64, ptr %{buffer}, i64 0"
        ));
        let grown_count = self.temp("lapp_grown_count");
        lines.push(format!("%{grown_count} = add i64 %{count}, 1"));
        lines.push(format!("store i64 %{grown_count}, ptr %{header}"));
        format!("%{buffer}")
    }

    /// Materializes `zip(xs, ys)` behind `list(...)`: one fresh tuple buffer
    /// per pair, pointers stored in an outer buffer tagged `zipped`.
    ///
    /// Only plain int lists qualify. A bool element pair would print as ints
    /// inside the tuple, so it declines here and the loop form covers it
    /// instead. Subscripting or iterating the result declines elsewhere,
    /// because this path cannot rebuild a tuple view out of the stored bits.
    fn zip_materialize(
        &mut self,
        lines: &mut Vec<String>,
        args: &[crate::ast::Argument],
        env: &mut Env,
    ) -> CgValue {
        if args.len() != 2 || args.iter().any(|argument| argument.name.is_some()) {
            panic!("zip() form is not supported in codegen");
        }
        let mut sides: Vec<(String, usize)> = Vec::new();
        for argument in args {
            let value = self.expression(lines, &argument.value, env);
            match value {
                CgValue::IntList {
                    ptr,
                    len,
                    element: None,
                    bools,
                } => {
                    // An empty side has no elements whose bool-ness could be
                    // misprinted.
                    if bools && len > 0 {
                        panic!("zip() of bool lists declines");
                    }
                    sides.push((ptr, len));
                }
                _ => panic!("zip() needs plain int lists"),
            }
        }
        let total = sides[0].1.min(sides[1].1);
        let outer = self.temp("zipm_out");
        lines.push(format!(
            "%{outer} = call ptr @malloc(i64 {})",
            (total + 1) * 8
        ));
        let header = self.temp("zipm_header");
        lines.push(format!(
            "%{header} = getelementptr inbounds i64, ptr %{outer}, i64 0"
        ));
        lines.push(format!("store i64 {total}, ptr %{header}"));
        for index in 0..total {
            let inner = self.temp("zipm_inner");
            lines.push(format!("%{inner} = call ptr @malloc(i64 24)"));
            let inner_header = self.temp("zipm_inner_header");
            lines.push(format!(
                "%{inner_header} = getelementptr inbounds i64, ptr %{inner}, i64 0"
            ));
            lines.push(format!("store i64 2, ptr %{inner_header}"));
            for (position, (base, _)) in sides.iter().enumerate() {
                let source = self.temp("zipm_source");
                lines.push(format!(
                    "%{source} = getelementptr inbounds i64, ptr %{base}, i64 {}",
                    index + 1
                ));
                let loaded = self.temp("zipm_loaded");
                lines.push(format!("%{loaded} = load i64, ptr %{source}"));
                let target = self.temp("zipm_target");
                lines.push(format!(
                    "%{target} = getelementptr inbounds i64, ptr %{inner}, i64 {}",
                    position + 1
                ));
                lines.push(format!("store i64 %{loaded}, ptr %{target}"));
            }
            let integer = self.temp("zipm_int");
            lines.push(format!("%{integer} = ptrtoint ptr %{inner} to i64"));
            let slot = self.temp("zipm_slot");
            lines.push(format!(
                "%{slot} = getelementptr inbounds i64, ptr %{outer}, i64 {}",
                index + 1
            ));
            lines.push(format!("store i64 %{integer}, ptr %{slot}"));
        }
        self.list_inner_open
            .insert(outer.clone(), vec![('(', false); total]);
        CgValue::IntList {
            ptr: outer,
            len: total,
            element: Some("zipped".to_string()),
            bools: false,
        }
    }

    /// Lowers `list.index(value)`: the first position of `value`.
    ///
    /// The walk stops at the first match, so it is `count` with the loop
    /// short-circuited. Index 0 of the buffer holds the count, so element `i`
    /// lives at index `i + 1`.
    fn list_index(
        &mut self,
        lines: &mut Vec<String>,
        ptr: &str,
        len: usize,
        value: &str,
    ) -> CgValue {
        let found = self.temp("lidx_found");
        lines.push(format!("%{found} = alloca i64"));
        lines.push(format!("store i64 -1, ptr %{found}"));
        let hit = self.block("lidx_hit");
        let done = self.block("lidx_done");
        let index = self.temp("lidx_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let check = self.block("lidx_check");
        let body = self.block("lidx_body");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("lidx_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let inside = self.temp("lidx_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, {len}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let slot = self.temp("lidx_slot");
        lines.push(format!("%{slot} = add i64 %{counter}, 1"));
        let element = self.temp("lidx_element");
        lines.push(format!(
            "%{element} = getelementptr inbounds i64, ptr %{ptr}, i64 %{slot}"
        ));
        let stored = self.temp("lidx_stored");
        lines.push(format!("%{stored} = load i64, ptr %{element}"));
        let equal = self.temp("lidx_equal");
        lines.push(format!("%{equal} = icmp eq i64 %{stored}, {value}"));
        // A miss ends the walk at the end; the found case is checked after the
        // step so both land in one block.
        let step = self.block("lidx_step");
        lines.push(format!("br i1 %{equal}, label %{hit}, label %{step}"));
        lines.push(format!("{step}:"));
        let next = self.temp("lidx_next");
        lines.push(format!("%{next} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{hit}:"));
        lines.push(format!("store i64 %{counter}, ptr %{found}"));
        lines.push(format!("br label %{done}"));
        lines.push(format!("{done}:"));
        // An absent value reports the error and stops, like a bad subscript
        // does, instead of handing back the -1 sentinel as a result.
        let answer = self.temp("lidx_answer");
        lines.push(format!("%{answer} = load i64, ptr %{found}"));
        let absent = self.temp("lidx_absent");
        lines.push(format!("%{absent} = icmp eq i64 %{answer}, -1"));
        let missing = self.block("lidx_missing");
        let present = self.block("lidx_present");
        lines.push(format!(
            "br i1 %{absent}, label %{missing}, label %{present}"
        ));
        lines.push(format!("{missing}:"));
        let message = self.string_global("ValueError: list.index(x): x not in list\n");
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call i32 (ptr, ...) @printf(ptr @{message})"
        ));
        lines.push("call void @exit(i32 1)".to_string());
        lines.push("unreachable".to_string());
        lines.push(format!("{present}:"));
        CgValue::Int(format!("%{answer}"))
    }

    /// Lowers `list.count(value)`: how many elements equal `value`.
    ///
    /// The counter starts at zero and every match adds one, so an absent value
    /// needs no special case. Index 0 of the buffer holds the count, so element
    /// `i` lives at index `i + 1`.
    fn list_count(
        &mut self,
        lines: &mut Vec<String>,
        ptr: &str,
        len: usize,
        value: &str,
    ) -> CgValue {
        let total = self.temp("lcount_total");
        lines.push(format!("%{total} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{total}"));
        let index = self.temp("lcount_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let check = self.block("lcount_check");
        let body = self.block("lcount_body");
        let hit = self.block("lcount_hit");
        let step = self.block("lcount_step");
        let done = self.block("lcount_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("lcount_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let inside = self.temp("lcount_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, {len}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let slot = self.temp("lcount_slot");
        lines.push(format!("%{slot} = add i64 %{counter}, 1"));
        let element = self.temp("lcount_element");
        lines.push(format!(
            "%{element} = getelementptr inbounds i64, ptr %{ptr}, i64 %{slot}"
        ));
        let stored = self.temp("lcount_stored");
        lines.push(format!("%{stored} = load i64, ptr %{element}"));
        let equal = self.temp("lcount_equal");
        lines.push(format!("%{equal} = icmp eq i64 %{stored}, {value}"));
        lines.push(format!("br i1 %{equal}, label %{hit}, label %{step}"));
        lines.push(format!("{hit}:"));
        let current = self.temp("lcount_current");
        lines.push(format!("%{current} = load i64, ptr %{total}"));
        let grown = self.temp("lcount_grown");
        lines.push(format!("%{grown} = add i64 %{current}, 1"));
        lines.push(format!("store i64 %{grown}, ptr %{total}"));
        lines.push(format!("br label %{step}"));
        lines.push(format!("{step}:"));
        let next = self.temp("lcount_next");
        lines.push(format!("%{next} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        let found = self.temp("lcount_found");
        lines.push(format!("%{found} = load i64, ptr %{total}"));
        CgValue::Int(format!("%{found}"))
    }

    /// Lowers `dict.get(key, default)`: the value stored under `key`, or the
    /// default when the key is absent.
    ///
    /// The default is written into the result slot before the scan starts, so
    /// a missing key needs no extra branch at the end. The scan is the same
    /// linear walk the subscript uses, because the native dict is a flat array
    /// of key and value pairs.
    fn dict_get_or(
        &mut self,
        lines: &mut Vec<String>,
        ptr: &str,
        key: &str,
        default: &str,
    ) -> CgValue {
        let result = self.temp("dget_result");
        lines.push(format!("%{result} = alloca i64"));
        lines.push(format!("store i64 {default}, ptr %{result}"));
        let count = self.temp("dget_count");
        lines.push(format!("%{count} = load i64, ptr %{ptr}"));
        let index = self.temp("dget_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let check = self.block("dget_check");
        let body = self.block("dget_body");
        let hit = self.block("dget_hit");
        let step = self.block("dget_step");
        let done = self.block("dget_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("dget_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let inside = self.temp("dget_inside");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, %{count}"));
        lines.push(format!("br i1 %{inside}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let doubled = self.temp("dget_doubled");
        lines.push(format!("%{doubled} = mul i64 %{counter}, 2"));
        let key_slot = self.temp("dget_key_slot");
        lines.push(format!("%{key_slot} = add i64 %{doubled}, 1"));
        let key_gep = self.temp("dget_key_gep");
        lines.push(format!(
            "%{key_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{key_slot}"
        ));
        let stored = self.temp("dget_stored");
        lines.push(format!("%{stored} = load i64, ptr %{key_gep}"));
        let equal = self.temp("dget_equal");
        lines.push(format!("%{equal} = icmp eq i64 %{stored}, {key}"));
        lines.push(format!("br i1 %{equal}, label %{hit}, label %{step}"));
        lines.push(format!("{hit}:"));
        let value_slot = self.temp("dget_value_slot");
        lines.push(format!("%{value_slot} = add i64 %{doubled}, 2"));
        let value_gep = self.temp("dget_value_gep");
        lines.push(format!(
            "%{value_gep} = getelementptr inbounds i64, ptr %{ptr}, i64 %{value_slot}"
        ));
        let value = self.temp("dget_value");
        lines.push(format!("%{value} = load i64, ptr %{value_gep}"));
        lines.push(format!("store i64 %{value}, ptr %{result}"));
        lines.push(format!("br label %{done}"));
        lines.push(format!("{step}:"));
        let next = self.temp("dget_next");
        lines.push(format!("%{next} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        let found = self.temp("dget_found");
        lines.push(format!("%{found} = load i64, ptr %{result}"));
        CgValue::Int(format!("%{found}"))
    }

    /// Emits the run-time strip helper. Bit 0 of `%mode` strips the left
    /// edge, bit 1 the right edge. Whitespace is the set CPython strips by
    /// default: space, tab, newline, carriage return, vertical tab and form
    /// feed. The result is a fresh buffer, so the subject is never modified.
    fn str_strip(&mut self) -> Vec<String> {
        self.overflow_used = false;
        let mut lines = vec![
            "define ptr @rune_str_strip(ptr %s, i64 %mode) {".to_string(),
            "entry:".to_string(),
        ];
        let len = self.temp("ss_len");
        lines.push(format!("%{len} = call i64 @strlen(ptr %s)"));
        let start = self.temp("ss_start");
        lines.push(format!("%{start} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{start}"));
        let end = self.temp("ss_end");
        lines.push(format!("%{end} = alloca i64"));
        lines.push(format!("store i64 %{len}, ptr %{end}"));
        // Left edge.
        let left_test = self.block("ss_left_test");
        let left_body = self.block("ss_left_body");
        let left_next = self.block("ss_left_next");
        let right_test = self.block("ss_right_test");
        let left_bit = self.temp("ss_left_bit");
        lines.push(format!("%{left_bit} = and i64 %mode, 1"));
        let left_on = self.temp("ss_left_on");
        lines.push(format!("%{left_on} = icmp ne i64 %{left_bit}, 0"));
        lines.push(format!(
            "br i1 %{left_on}, label %{left_test}, label %{right_test}"
        ));
        lines.push(format!("{left_test}:"));
        let counter = self.temp("ss_left_i");
        lines.push(format!("%{counter} = load i64, ptr %{start}"));
        let inside = self.temp("ss_left_in");
        lines.push(format!("%{inside} = icmp slt i64 %{counter}, %{len}"));
        lines.push(format!(
            "br i1 %{inside}, label %{left_body}, label %{right_test}"
        ));
        lines.push(format!("{left_body}:"));
        let pointer = self.temp("ss_left_p");
        lines.push(format!(
            "%{pointer} = getelementptr inbounds i8, ptr %s, i64 %{counter}"
        ));
        let character = self.temp("ss_left_c");
        lines.push(format!("%{character} = load i8, ptr %{pointer}"));
        let blank = self.temp("ss_left_blank");
        lines.push(format!(
            "%{blank} = call i1 @rune_is_space(i8 %{character})"
        ));
        lines.push(format!(
            "br i1 %{blank}, label %{left_next}, label %{right_test}"
        ));
        lines.push(format!("{left_next}:"));
        let stepped = self.temp("ss_left_step");
        lines.push(format!("%{stepped} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{stepped}, ptr %{start}"));
        lines.push(format!("br label %{left_test}"));
        // Right edge.
        lines.push(format!("{right_test}:"));
        let right_test = self.block("ss_right_loop_test");
        let right_body = self.block("ss_right_body");
        let right_next = self.block("ss_right_next");
        let allocate = self.block("ss_allocate");
        let right_bit = self.temp("ss_right_bit");
        lines.push(format!("%{right_bit} = and i64 %mode, 2"));
        let right_on = self.temp("ss_right_on");
        lines.push(format!("%{right_on} = icmp ne i64 %{right_bit}, 0"));
        lines.push(format!(
            "br i1 %{right_on}, label %{right_test}, label %{allocate}"
        ));
        lines.push(format!("{right_test}:"));
        let head = self.temp("ss_right_head");
        lines.push(format!("%{head} = load i64, ptr %{start}"));
        let tail = self.temp("ss_right_tail");
        lines.push(format!("%{tail} = load i64, ptr %{end}"));
        let above = self.temp("ss_right_above");
        lines.push(format!("%{above} = icmp ugt i64 %{tail}, %{head}"));
        lines.push(format!(
            "br i1 %{above}, label %{right_body}, label %{allocate}"
        ));
        lines.push(format!("{right_body}:"));
        let before = self.temp("ss_right_before");
        lines.push(format!("%{before} = sub i64 %{tail}, 1"));
        let pointer = self.temp("ss_right_p");
        lines.push(format!(
            "%{pointer} = getelementptr inbounds i8, ptr %s, i64 %{before}"
        ));
        let character = self.temp("ss_right_c");
        lines.push(format!("%{character} = load i8, ptr %{pointer}"));
        let blank = self.temp("ss_right_blank");
        lines.push(format!(
            "%{blank} = call i1 @rune_is_space(i8 %{character})"
        ));
        lines.push(format!(
            "br i1 %{blank}, label %{right_next}, label %{allocate}"
        ));
        lines.push(format!("{right_next}:"));
        lines.push(format!("store i64 %{before}, ptr %{end}"));
        lines.push(format!("br label %{right_test}"));
        // Copy the kept slice into a fresh buffer.
        lines.push(format!("{allocate}:"));
        let kept_start = self.temp("ss_kept_start");
        lines.push(format!("%{kept_start} = load i64, ptr %{start}"));
        let kept_end = self.temp("ss_kept_end");
        lines.push(format!("%{kept_end} = load i64, ptr %{end}"));
        let kept = self.temp("ss_kept");
        lines.push(format!("%{kept} = sub i64 %{kept_end}, %{kept_start}"));
        let bytes = self.temp("ss_bytes");
        lines.push(format!("%{bytes} = add i64 %{kept}, 1"));
        let buffer = self.temp("ss_buffer");
        lines.push(format!("%{buffer} = call ptr @malloc(i64 %{bytes})"));
        let index = self.temp("ss_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let copy_test = self.block("ss_copy_test");
        let copy_body = self.block("ss_copy_body");
        lines.push(format!("br label %{copy_test}"));
        lines.push(format!("{copy_test}:"));
        let position = self.temp("ss_copy_i");
        lines.push(format!("%{position} = load i64, ptr %{index}"));
        let room = self.temp("ss_copy_in");
        lines.push(format!("%{room} = icmp slt i64 %{position}, %{kept}"));
        let copy_done = self.block("ss_copy_done");
        lines.push(format!(
            "br i1 %{room}, label %{copy_body}, label %{copy_done}"
        ));
        lines.push(format!("{copy_body}:"));
        let source_slot = self.temp("ss_source");
        lines.push(format!(
            "%{source_slot} = add i64 %{position}, %{kept_start}"
        ));
        let source = self.temp("ss_source_p");
        lines.push(format!(
            "%{source} = getelementptr inbounds i8, ptr %s, i64 %{source_slot}"
        ));
        let value = self.temp("ss_value");
        lines.push(format!("%{value} = load i8, ptr %{source}"));
        let target = self.temp("ss_target");
        lines.push(format!(
            "%{target} = getelementptr inbounds i8, ptr %{buffer}, i64 %{position}"
        ));
        lines.push(format!("store i8 %{value}, ptr %{target}"));
        let next = self.temp("ss_copy_step");
        lines.push(format!("%{next} = add i64 %{position}, 1"));
        lines.push(format!("store i64 %{next}, ptr %{index}"));
        lines.push(format!("br label %{copy_test}"));
        lines.push(format!("{copy_done}:"));
        let terminator = self.temp("ss_terminator");
        lines.push(format!(
            "%{terminator} = getelementptr inbounds i8, ptr %{buffer}, i64 %{kept}"
        ));
        lines.push(format!("store i8 0, ptr %{terminator}"));
        lines.push(format!("ret ptr %{buffer}"));
        lines.push("}".to_string());
        // The whitespace set CPython strips by default.
        lines.push("define i1 @rune_is_space(i8 %c) {".to_string());
        lines.push("entry:".to_string());
        let mut tests = Vec::new();
        for (name, code) in [
            ("space", 32),
            ("tab", 9),
            ("newline", 10),
            ("return", 13),
            ("vtab", 11),
            ("form", 12),
        ] {
            let test = self.temp(&format!("ws_{name}"));
            lines.push(format!("%{test} = icmp eq i8 %c, {code}"));
            tests.push(test);
        }
        let mut accumulated = tests[0].clone();
        for test in &tests[1..] {
            let merged = self.temp("ws_or");
            lines.push(format!("%{merged} = or i1 %{accumulated}, %{test}"));
            accumulated = merged;
        }
        lines.push(format!("ret i1 %{accumulated}"));
        lines.push("}".to_string());
        lines
    }

    /// Lowers `startswith` and `endswith` on two native strings.
    ///
    /// `startswith` compares the first `strlen(prefix)` bytes. `endswith`
    /// first proves the subject is at least as long as the suffix, because a
    /// shorter subject would make the offset negative; the proof gates the
    /// result through `and`, so the offset is clamped to zero and the
    /// comparison never reads before the buffer.
    fn str_prefix(
        &mut self,
        lines: &mut Vec<String>,
        subject: &str,
        prefix: &str,
        is_suffix: bool,
    ) -> CgValue {
        let prefix_len = self.temp("sp_prefix_len");
        lines.push(format!("%{prefix_len} = call i64 @strlen(ptr {prefix})"));
        if !is_suffix {
            let compared = self.temp("sp_cmp");
            lines.push(format!(
                "%{compared} = call i32 @strncmp(ptr {subject}, ptr {prefix}, i64 %{prefix_len})"
            ));
            let matched = self.temp("sp_match");
            lines.push(format!("%{matched} = icmp eq i32 %{compared}, 0"));
            return CgValue::Bool(format!("%{matched}"));
        }
        let subject_len = self.temp("sp_subject_len");
        lines.push(format!("%{subject_len} = call i64 @strlen(ptr {subject})"));
        let long_enough = self.temp("sp_long_enough");
        lines.push(format!(
            "%{long_enough} = icmp uge i64 %{subject_len}, %{prefix_len}"
        ));
        let offset = self.temp("sp_offset");
        lines.push(format!("%{offset} = sub i64 %{subject_len}, %{prefix_len}"));
        let safe_offset = self.temp("sp_safe_offset");
        lines.push(format!(
            "%{safe_offset} = select i1 %{long_enough}, i64 %{offset}, i64 0"
        ));
        let tail = self.temp("sp_tail");
        lines.push(format!(
            "%{tail} = getelementptr inbounds i8, ptr {subject}, i64 %{safe_offset}"
        ));
        let compared = self.temp("sp_cmp");
        lines.push(format!(
            "%{compared} = call i32 @strncmp(ptr %{tail}, ptr {prefix}, i64 %{prefix_len})"
        ));
        let matched = self.temp("sp_match");
        lines.push(format!("%{matched} = icmp eq i32 %{compared}, 0"));
        let result = self.temp("sp_result");
        lines.push(format!("%{result} = and i1 %{long_enough}, %{matched}"));
        CgValue::Bool(format!("%{result}"))
    }

    /// True when an expression is built only from integer literals, the loop
    /// target and integer arithmetic, which always evaluates to an int. A
    /// call, an attribute or a subscript could hand back a bool, so those
    /// stay out and the list declines instead of guessing.
    fn arithmetic_over_target(element: &Expr, target: &str) -> bool {
        match element {
            Expr::Int(_) => true,
            Expr::Neg(inner) => Self::arithmetic_over_target(inner, target),
            Expr::Name(name) => name == target,
            Expr::Binary { op, left, right } => {
                matches!(
                    op,
                    BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Mod
                        | BinaryOp::FloorDiv
                ) && Self::arithmetic_over_target(left, target)
                    && Self::arithmetic_over_target(right, target)
            }
            _ => false,
        }
    }

    /// Prints a run-time int list as `[1, 2, 3]`. The header slot at index 0
    /// holds the count, so element `i` lives at index `i + 1`. An all-bool
    /// list prints `True` and `False` instead of `1` and `0`.
    fn print_int_list(
        &mut self,
        lines: &mut Vec<String>,
        ptr: &str,
        len: &str,
        bools: bool,
        open: char,
    ) {
        let is_tuple = open == '(';
        let open_global = self.string_global(&open.to_string());
        let close_global = self.string_global(if is_tuple { ")" } else { "]" });
        let comma = self.string_global(", ");
        let true_word = self.string_global("True");
        let false_word = self.string_global("False");
        self.print_text(lines, &open_global);
        let index = self.temp("pl_index");
        lines.push(format!("%{index} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index}"));
        let check = self.block("pl_check");
        let body = self.block("pl_body");
        let sep = self.block("pl_sep");
        let no_sep = self.block("pl_nosep");
        let next = self.block("pl_next");
        let done = self.block("pl_done");
        lines.push(format!("br label %{check}"));
        lines.push(format!("{check}:"));
        let counter = self.temp("pl_counter");
        lines.push(format!("%{counter} = load i64, ptr %{index}"));
        let condition = self.temp("pl_condition");
        lines.push(format!("%{condition} = icmp slt i64 %{counter}, {len}"));
        lines.push(format!("br i1 %{condition}, label %{body}, label %{done}"));
        lines.push(format!("{body}:"));
        let not_first = self.temp("pl_not_first");
        lines.push(format!("%{not_first} = icmp ne i64 %{counter}, 0"));
        lines.push(format!("br i1 %{not_first}, label %{sep}, label %{no_sep}"));
        lines.push(format!("{sep}:"));
        self.print_text(lines, &comma);
        lines.push(format!("br label %{no_sep}"));
        lines.push(format!("{no_sep}:"));
        let slot = self.temp("pl_slot");
        lines.push(format!("%{slot} = add i64 %{counter}, 1"));
        let element = self.temp("pl_element");
        lines.push(format!(
            "%{element} = getelementptr inbounds i64, ptr {ptr}, i64 %{slot}"
        ));
        let value = self.temp("pl_value");
        lines.push(format!("%{value} = load i64, ptr %{element}"));
        if bools {
            let is_false = self.temp("pl_is_false");
            lines.push(format!("%{is_false} = icmp eq i64 %{value}, 0"));
            let true_ptr = self.text_pointer(lines, &true_word);
            let false_ptr = self.text_pointer(lines, &false_word);
            let selected = self.temp("pl_selected");
            lines.push(format!(
                "%{selected} = select i1 %{is_false}, ptr %{false_ptr}, ptr %{true_ptr}"
            ));
            let call = self.temp("call");
            lines.push(format!(
                "%{call} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{selected})"
            ));
        } else {
            let call = self.temp("call");
            lines.push(format!(
                "%{call} = call i32 (ptr, ...) @printf(ptr @rune_fmt_raw, i64 %{value})"
            ));
        }
        lines.push(format!("br label %{next}"));
        lines.push(format!("{next}:"));
        let stepped = self.temp("pl_stepped");
        lines.push(format!("%{stepped} = add i64 %{counter}, 1"));
        lines.push(format!("store i64 %{stepped}, ptr %{index}"));
        lines.push(format!("br label %{check}"));
        lines.push(format!("{done}:"));
        if is_tuple && len == "1" {
            // Python prints a one element tuple as `(1,)`.
            let trailing = self.string_global(",");
            self.print_text(lines, &trailing);
        }
        self.print_text(lines, &close_global);
    }

    /// Emits the load of a string global's first byte pointer.
    fn text_pointer(&mut self, lines: &mut Vec<String>, global: &str) -> String {
        let length = self.string_len(global);
        let pointer = self.temp("tp");
        lines.push(format!(
            "%{pointer} = getelementptr inbounds [{length} x i8], ptr @{global}, i64 0, i64 0"
        ));
        format!("%{pointer}")
    }

    /// Prints one string global through `printf`.
    fn print_text(&mut self, lines: &mut Vec<String>, global: &str) {
        let pointer = self.text_pointer(lines, global);
        let call = self.temp("call");
        lines.push(format!(
            "%{call} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr {pointer})"
        ));
    }

    fn string_len(&self, global: &str) -> usize {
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

    fn isinstance_builtin(value: &CgValue, type_name: &str) -> Option<bool> {
        value.matches_builtin_type(type_name)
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

/// Formate un littéral flottant Python pour LLVM IR. LLVM exige une virgule
/// décimale dans les constantes `double` (par exemple `2.0`, pas `2`).
fn float_literal(value: f64) -> String {
    let s = value.to_string();
    if s.contains('.')
        || s.contains('e')
        || s.contains('E')
        || s == "inf"
        || s == "-inf"
        || s == "nan"
    {
        s
    } else {
        format!("{s}.0")
    }
}

fn symbol(name: &str) -> String {
    format!("rune_{}", sanitize(name))
}

/// Binds a loop item, unpacking a nested list for a multi-target loop.
fn bind_targets(lines: &mut Vec<String>, scope: &mut Env, target: &str, value: &str) {
    let targets: Vec<&str> = target
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    if targets.len() <= 1 {
        scope.insert(target.trim().to_string(), CgValue::Int(format!("%{value}")));
        return;
    }
    let item = format!("item{value}");
    lines.push(format!("%{item} = inttoptr i64 %{value} to ptr"));
    for (index, name) in targets.iter().enumerate() {
        let slot = format!("slot{value}_{index}");
        lines.push(format!(
            "%{slot} = getelementptr inbounds i64, ptr %{item}, i64 {}",
            index + 1
        ));
        let part = format!("part{value}_{index}");
        lines.push(format!("%{part} = load i64, ptr %{slot}"));
        scope.insert(name.to_string(), CgValue::Int(format!("%{part}")));
    }
}

/// A method as a plain function whose first parameter is the instance.
fn synthetic_method(class: &Class, method: &Function) -> Function {
    let mut instance_parameters = method.instance_parameters.clone();
    if let Some(first) = method.parameters.first() {
        instance_parameters.push((first.clone(), class.name.clone()));
    }
    // Every instance parameter (e.g. `self`) must also appear as a regular
    // parameter so it is bound in the callee's environment.
    let mut parameters = method.parameters.clone();
    for (name, _) in &method.instance_parameters {
        if !parameters.contains(name) {
            parameters.push(name.clone());
        }
    }
    Function {
        name: format!("{}_{}", class.name, method.name),
        parameters,
        defaults: method.defaults.clone(),
        keyword_only: method.keyword_only.clone(),
        vararg: method.vararg.clone(),
        kwarg: method.kwarg.clone(),
        string_parameters: method.string_parameters.clone(),
        list_parameters: method.list_parameters.clone(),
        instance_parameters,
        body: method.body.clone(),
    }
}

fn class_info(class: &Class) -> ClassInfo {
    let Some(init) = class
        .methods
        .iter()
        .find(|method| method.name == "__init__")
    else {
        return ClassInfo::default();
    };
    let mut fields: Vec<FieldInfo> = Vec::new();
    for statement in &init.body {
        let Stmt::SetAttribute {
            object,
            name,
            value,
        } = statement
        else {
            continue;
        };
        if object != "self" || fields.iter().any(|field| field.name == *name) {
            continue;
        }
        let is_string =
            matches!(value, Expr::Name(parameter) if init.string_parameters.contains(parameter));
        let instance = match value {
            Expr::Name(parameter) => init
                .instance_parameters
                .iter()
                .find(|(name, _)| name == parameter)
                .map(|(_, class)| class.clone()),
            _ => None,
        };
        fields.push(FieldInfo {
            name: name.clone(),
            is_string,
            instance,
        });
    }
    ClassInfo { fields }
}

fn pointer_return(function: &Function) -> Option<PointerReturn> {
    fn scan(body: &[Stmt], kind: &mut Option<PointerReturn>) {
        for statement in body {
            match statement {
                Stmt::Return(Expr::Element(_) | Expr::FString(_) | Expr::String(_)) => {
                    *kind = Some(PointerReturn::Text);
                }
                Stmt::Return(Expr::List(_)) => {
                    if kind.is_none() {
                        *kind = Some(PointerReturn::List);
                    }
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    scan(then_body, kind);
                    scan(else_body, kind);
                }
                _ => {}
            }
        }
    }
    let mut kind = None;
    scan(&function.body, &mut kind);
    kind
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_string_parameter_is_a_pointer() {
        let items =
            crate::parser::parse("def greet(name: str):\n    print(name)\n\n\ngreet(\"hi\")\n")
                .unwrap();
        let ir = emit_ir(&items);
        assert!(ir.contains("define i64 @rune_greet(ptr %name)"), "{ir}");
        assert!(ir.contains("@rune_greet(ptr %"), "{ir}");
    }

    #[test]
    fn test_static_element_is_compiled_to_a_string() {
        let items = crate::parser::parse("print(<p>hi</p>)\n").unwrap();
        let ir = emit_ir(&items);
        assert!(ir.contains("@rune_str_"), "{ir}");
        assert!(ir.contains("call i32 (ptr, ...) @printf"));
    }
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
    fn test_try_emit_ir_declines_source_the_codegen_cannot_lower() {
        // `import os` (module non-math) ne peut pas être compilé -> panic
        // dans le codegen -> try_emit_ir retourne None.
        let items = parser::parse("import os\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_returns_ir_for_the_native_subset() {
        let items = parser::parse(include_str!("../examples/fib.py")).unwrap();
        assert!(try_emit_ir(&items)
            .unwrap()
            .contains("define i64 @rune_fib"));
    }

    #[test]
    fn test_emit_ir_branches_on_a_condition() {
        let source = "def f(n):\n    if n:\n        return 1\n    return 0\n";
        let items = parser::parse(source).unwrap();
        assert!(emit_ir(&items).contains("icmp ne i64"));
    }

    #[test]
    fn test_emit_ir_checks_integer_overflow() {
        for (source, intrinsic) in [
            (
                "def f(n):\n    return n + 1\n",
                "@llvm.sadd.with.overflow.i64",
            ),
            (
                "def f(n):\n    return n - 1\n",
                "@llvm.ssub.with.overflow.i64",
            ),
            (
                "def f(n):\n    return n * 2\n",
                "@llvm.smul.with.overflow.i64",
            ),
        ] {
            let ir = emit_ir(&parser::parse(source).unwrap());
            assert!(ir.contains(intrinsic), "{source}: {ir}");
            assert!(ir.contains("overflow:"), "{source}: {ir}");
        }
    }

    #[test]
    fn test_emit_ir_omits_the_overflow_block_without_arithmetic() {
        let ir = emit_ir(&parser::parse("def f(n):\n    return n < 1\n").unwrap());
        assert!(!ir.contains("overflow:"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_while_loop() {
        let source =
            "i = 0\ntotal = 0\nwhile i < 3:\n    total = total + i\n    i = i + 1\nprint(total)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("while loop should be native-compilable");
        assert!(ir.contains("while_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_aug_assign() {
        let source = "n = 1\nn += 2\nn *= 3\nprint(n)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("aug assign should be native-compilable");
        assert!(ir.contains("@llvm.sadd.with.overflow.i64"), "{ir}");
        assert!(ir.contains("@llvm.smul.with.overflow.i64"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_break_and_continue() {
        let source = "i = 0\ntotal = 0\nwhile i < 10:\n    i = i + 1\n    if i == 3:\n        continue\n    if i == 8:\n        break\n    total = total + i\nprint(total)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("break/continue should be native-compilable");
        assert!(ir.contains("br label %"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_break_and_continue_in_for_loop() {
        let source = "total = 0\nfor i in [1, 2, 3, 4, 5]:\n    if i == 2:\n        continue\n    if i == 5:\n        break\n    total = total + i\nprint(total)\n";
        let items = parser::parse(source).unwrap();
        assert!(try_emit_ir(&items).is_some());
    }

    #[test]
    fn test_try_emit_ir_declines_break_outside_loop() {
        let items = parser::parse("break\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_not() {
        let items = parser::parse("print(not False)\nprint(not 0)\n").unwrap();
        let ir = try_emit_ir(&items).expect("not should be native-compilable");
        assert!(ir.contains("xor i1"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_short_circuit_and_or() {
        let source =
            "a = 0 and 9223372036854775807\nb = 1 or 9223372036854775807\nprint(a)\nprint(b)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("short-circuit and/or should be native-compilable");
        assert!(ir.contains("logicval"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_mixed_short_circuit_operands() {
        let items = parser::parse("print(False and 5)\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_unary_negation() {
        let items = parser::parse("x = 7\nprint(-5)\nprint(-x)\n").unwrap();
        let ir = try_emit_ir(&items).expect("unary negation should be native-compilable");
        assert!(ir.contains("@llvm.ssub.with.overflow.i64(i64 0,"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_negation_of_string() {
        let items = parser::parse("print(-\"a\")\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_subscript_and_assignment() {
        let source =
            "items = [4, 5, 6]\nprint(items[0])\nprint(items[-1])\nitems[1] = 9\nprint(items[1])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items)
            .expect("list subscript and item assignment should be native-compilable");
        assert!(ir.contains("idx_ok"), "{ir}");
        assert!(ir.contains("idx_err"), "{ir}");
        assert!(ir.contains("idx_adjust"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_slice_subscript() {
        // A slice is a run-time list, so it carries its bool-ness for the
        // printer instead of declining.
        let items = parser::parse("print([1, 2][0:1])\n").unwrap();
        let ir = try_emit_ir(&items).expect("a slice should be printable");
        assert!(ir.contains("lp_count"), "{ir}");
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_main_switches_output_to_binary_mode() {
        let items = parser::parse("print(1)\n").unwrap();
        let ir = try_emit_ir(&items).expect("print(1) should be native-compilable");
        assert!(ir.contains("declare i32 @_setmode(i32, i32)"), "{ir}");
        assert!(ir.contains("call i32 @_setmode(i32 1, i32 32768)"), "{ir}");
        assert!(ir.contains("call i32 @_setmode(i32 2, i32 32768)"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_assign_targets() {
        let source = "a = b = 5\nitems = [1, 2, 3]\na = b = items[2]\nprint(a)\nprint(b)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("chained assignment should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_aug_assign_target() {
        let source =
            "items = [1, 2, 3]\nitems[0] += 2\nitems[-1] *= 3\nprint(items[0])\nprint(items[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items)
            .expect("augmented subscript assignment should be native-compilable");
        assert!(ir.contains("idx_ok"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_tuple_unpacking() {
        let items = parser::parse("a, b = [1, 2]\n").unwrap();
        let ir = try_emit_ir(&items).expect("tuple unpacking should be native-compilable");
        assert!(ir.contains("unpack_ptr"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_set_attribute() {
        let source = "class Counter:\n    def __init__(self, start):\n        self.start = start\n\nc = Counter(5)\nc.start = 9\nprint(c.start)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("set attribute should be native-compilable");
        assert!(ir.contains("define ptr @rune_Counter"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_set_attribute_on_string_field() {
        let source = "class Box:\n    def __init__(self, label):\n        self.label = label\n\nb = Box(\"x\")\nb.label = \"y\"\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_del() {
        let source = "x = 5\ny = 2\ndel x\nx = y\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("del should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_del_of_undefined_name() {
        let items = parser::parse("del missing\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_global() {
        let source = "global x\nx = 1\nx = 2\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("global scope declaration should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_assert() {
        let source = "x = 5\nassert x == 5\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("assert should be native-compilable");
        assert!(ir.contains("assert_fail"), "{ir}");
        assert!(ir.contains("unreachable"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_assert_non_string_message() {
        let items = parser::parse("assert False, x\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_named() {
        let source = "x = 0\nif (n := 3) > 0:\n    print(n)\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("named expression should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_slice() {
        let source = "items = [1, 2, 3, 4, 5]\nx = items[1:4]\nprint(x[0])\nprint(x[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("slice should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_slice_with_step() {
        let source = "items = [1, 2, 3]\nprint(items[1:4:2])\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_tuple() {
        let source = "t = (1, 2, 3)\nprint(t[0])\nprint(t[-1])\nprint(t[1])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("tuple should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_dict() {
        let source = "d = {1: 10, 2: 20}\nprint(d[1])\nprint(d[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("dict should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_dict_non_int_key() {
        let source = "d = {\"a\": 1}\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_comp() {
        let source = "items = [1, 2, 3, 4, 5]\nsquares = [x * x for x in items]\nprint(squares[0])\nprint(squares[4])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list comp should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_list_comp_with_if() {
        let source = "items = [1, 2, 3, 4, 5]\nevens = [x for x in items if x % 2 == 0]\nprint(evens[0])\nprint(evens[1])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list comp with if should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_set_and_in() {
        let source = "s = {1, 2, 3}\nprint(2 in s)\nprint(5 in s)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("set and in should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_set_float_element() {
        let source = "s = {1.5}\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_set_comp() {
        let source = "items = [1, 2, 3, 4, 5]\nsquares = {x * x for x in items}\nprint(4 in squares)\nprint(25 in squares)\nprint(10 in squares)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("set comp should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_dict_comp() {
        let source =
            "items = [1, 2, 3]\nd = {x: x * 10 for x in items}\nprint(d[1])\nprint(d[3])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("dict comp should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_lambda() {
        let source = "f = lambda x: x + 1\nprint(f(5))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("lambda should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_float() {
        // Float assignment and comparison compile natively. Float-to-string
        // declines (#175), so a float value is observed through a comparison
        // here rather than printed.
        let source = "x = 3.5\ny = 2.0\nprint(x > y)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("float should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_float_print() {
        // Printing a float needs Python's shortest round-trip repr, which the
        // native path lacks, so it declines to the interpreter (#175).
        let source = "print(3.5)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_declines_float_to_int_conversion() {
        // Implicit float->int conversion is not compiled yet.
        let source = "x = int(3.5)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_gen_expr() {
        // Generator expression is materialized eagerly into a list for the MVP.
        let source = "items = [1, 2, 3]\ng = (x * 2 for x in items)\nprint(g[0])\nprint(g[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("gen expr should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_try_raise() {
        let source = "x = 1\ntry:\n    raise x\nexcept:\n    x = 2\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("try/raise should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_isinstance_builtin_type() {
        let source = "print(isinstance(1, int))\nprint(isinstance(True, bool))\nprint(isinstance('a', str))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("isinstance builtin types should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_isinstance_tuple_types() {
        let source = "print(isinstance(1, (str, int)))\nprint(isinstance(True, (str, list)))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("isinstance tuple types should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_dynamic_isinstance_type_name() {
        let source = "t = int\nprint(isinstance(1, t))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_len_of_dict() {
        let source = "d = {1: 10, 2: 20, 3: 30}\nprint(len(d))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("len(dict) should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_min_max_of_int_list() {
        let source = "x = [3, 1, 2]\nprint(min(x))\nprint(max(x))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("min/max(list) should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_any_all_int_list() {
        let source = "x = [0, 0, 1]\nprint(any(x))\nprint(all(x))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("any/all(list) should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_str_replace() {
        let source = "print('a-b'.replace('-', '+'))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("replace should be native-compilable");
        assert!(ir.contains("@rune_str_replace"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_str_replace_with_a_count() {
        // The count limits how many swaps happen, so the source declines and
        // the fallback computes it.
        let source = "print('abc'.replace('a', 'b', 1))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_dict_view_loops() {
        let source =
            "d = {1: 2}\nfor k, v in d.items():\n    print(k, v)\nfor v in d.values():\n    print(v)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("dict view loops should be native");
        assert!(ir.contains("dv_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_iteration_over_dict_keys() {
        let source = "d = {1: 2}\nfor k in d:\n    print(k)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("iterating dict keys should be native");
        assert!(ir.contains("offset_scaled"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_print_of_a_dict() {
        let source = "d = {1: 2}\nprint(d)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("print of a dict should be native");
        assert!(ir.contains("pd_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_int_of_a_decimal_literal() {
        let source = "print(int('3') + int('-4'))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("int of a decimal literal should be native");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_int_of_a_string_it_cannot_prove() {
        // Whitespace, underscores and a float all decline: the compiled path
        // has no way to raise the ValueError CPython raises.
        for source in [
            "print(int(' 3 '))\n",
            "print(int('1_0'))\n",
            "print(int('12.5'))\n",
        ] {
            let items = parser::parse(source).unwrap();
            assert_eq!(try_emit_ir(&items), None, "{source}");
        }
    }

    #[test]
    fn test_try_emit_ir_compiles_dict_membership() {
        let source = "print(1 in {1: 2})\nprint(3 in {1: 2})\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("dict membership should be native-compilable");
        assert!(ir.contains("dmem_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_dict_membership_of_a_non_integer() {
        let source = "print('a' in {1: 2})\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_str_split() {
        let source = "print('a,b,c'.split(','))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("split should be native-compilable");
        assert!(ir.contains("@rune_str_split"), "{ir}");
        assert!(ir.contains("@rune_print_repr"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_str_split_forms() {
        // The no-argument form splits on whitespace runs, an empty separator
        // is a ValueError, and a runtime separator could be empty.
        for source in [
            "print('a,b'.split())\n",
            "print('a,b'.split(''))\n",
            "sep = ','\nprint('a,b'.split(sep))\n",
            "print('a,b'.split(', ', ','))\n",
        ] {
            let items = parser::parse(source).unwrap();
            assert_eq!(try_emit_ir(&items), None, "{source}");
        }
    }

    #[test]
    fn test_try_emit_ir_compiles_round_of_a_literal() {
        let source = "print(round(2.5), round(3.5), round(-2.5), round(3))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("round of literals should be native");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_round_it_cannot_prove() {
        // A runtime float could overflow i64, a huge literal does not fit,
        // and the two-argument form returns a float.
        for source in [
            "x = 3.7\nprint(round(x))\n",
            "print(round(1e30))\n",
            "print(round(3.14159, 2))\n",
        ] {
            let items = parser::parse(source).unwrap();
            assert_eq!(try_emit_ir(&items), None, "{source}");
        }
    }

    #[test]
    fn test_try_emit_ir_compiles_list_of_zip() {
        let source = "print(list(zip([1, 2], [3, 4])))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list(zip) should be native-compilable");
        assert!(ir.contains("zipm_inner"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_print_of_nested_tuples() {
        let source = "print([(1, 2), (3, 4)])\nprint([[1, 2], [3]])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("nested tuples should print natively");
        assert!(ir.contains("pn_inner"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_list_of_a_bool_zip() {
        let source = "print(list(zip([True], [1])))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_zip_loop() {
        let source = "for a, b in zip([1, 2], [3, 4]):\n    print(a, b)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("a zip loop should be native-compilable");
        assert!(ir.contains("zip_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_zip_loop_of_bool_tuples() {
        // One tuple target over bool elements would print as ints.
        let source = "for p in zip([True], [1]):\n    print(p)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_append() {
        let source = "xs = [1, 2]\nxs.append(3)\nprint(xs)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list.append should be native-compilable");
        assert!(ir.contains("lapp_merge"), "{ir}");
        assert!(ir.contains("@realloc"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_append_in_a_loop() {
        // The variable is bound through a pointer slot, so growth inside the
        // loop reloads the current buffer every iteration.
        let source = "xs = [1]\nfor i in range(3):\n    xs.append(i)\nprint(xs)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("loop append should be native");
        assert!(ir.contains("lslot"), "{ir}");
        assert!(ir.contains("lapp_merge"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_append_on_an_escaped_list() {
        // The buffer's pointer is stored in the outer list, so growing it
        // would leave that copy pointing at freed memory.
        let source = "xs = [1]\nouter = [xs]\nxs.append(2)\nprint(xs)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_reverse() {
        let source = "xs = [1, 2, 3]\nxs.reverse()\nprint(xs)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list.reverse should be native-compilable");
        assert!(ir.contains("lrev_test"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_list_reverse_of_a_nested_list() {
        let source = "xs = [[1], [2]]\nxs.reverse()\nprint(xs)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_index() {
        let source = "xs = [1, 2, 1]\nprint(xs.index(2))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list.index should be native-compilable");
        assert!(ir.contains("lidx_check"), "{ir}");
        assert!(ir.contains("lidx_missing"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_list_index_of_a_non_integer() {
        let source = "print([1, 2].index('a'))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_count() {
        let source = "print([1, 2, 1].count(1))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list.count should be native-compilable");
        assert!(ir.contains("lcount_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_list_count_of_a_non_integer() {
        let source = "print([1, 2].count('a'))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_sorted_in_reverse() {
        let source = "xs = [3, 1, 2]\nprint(sorted(xs, reverse=True))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("sorted(reverse=True) should be native");
        assert!(ir.contains("srev_test"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_sorted_with_another_keyword() {
        let source = "print(sorted([3, 1], key=len))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_concatenation() {
        let source = "xs = [1, 2]\nys = [3]\nprint(xs + ys)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list concatenation should be native");
        assert!(ir.contains("lcat_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_list_concatenation_of_mixed_boolness() {
        // CPython prints `[1, True]`, a shape the plain list printer cannot
        // reproduce, so the concatenation declines.
        let source = "print([1] + [True])\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_dict_get_with_a_default() {
        let source = "d = {1: 10}\nprint(d.get(2, 0))\nprint(d.get(1, 0))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("dict.get should be native-compilable");
        assert!(ir.contains("dget_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_dict_get_without_a_default() {
        // The one argument form returns None for a missing key, and the
        // compiled path cannot hold a None next to an int in one value.
        let source = "d = {1: 10}\nprint(d.get(1))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_declines_dict_get_with_a_string_key() {
        // A string key would reach the scan as a pointer, where it could match
        // a value by accident.
        let source = "d = {1: 10}\nprint(d.get('a', 0))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_a_bound_exception() {
        // Stage 1 of #264: the raised exception is a heap object and the
        // handler releases it, which is the first `free` the compiled path
        // emits.
        let source =
            "try:\n    raise ValueError(\"boom\")\nexcept ValueError as e:\n    print(e)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("a bound exception should be native");
        assert!(ir.contains("@rune_exc_new"), "{ir}");
        assert!(ir.contains("@rune_exc_free"), "{ir}");
        assert!(ir.contains("call void @free"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_a_handler_of_another_type() {
        // The compiled handler runs for every raise in the body, so a handler
        // naming a type the body does not raise declines.
        let source = "try:\n    raise ValueError(\"boom\")\nexcept KeyError as e:\n    print(e)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_string_repetition() {
        // Both sides of the operator repeat the string.
        let source = "print('ab' * 3)\nprint(3 * 'ab')\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("string repetition should be native");
        assert!(ir.contains("@rune_str_repeat"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_string_repetition_by_a_bool() {
        // CPython reads True as 1; the compiled path declines rather than
        // blur the two.
        let source = "print('ab' * True)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_str_find() {
        let source = "print('hello'.find('ll'))\nprint('hello'.find('xyz'))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("find should be native-compilable");
        assert!(ir.contains("@strstr"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_str_find_with_a_window() {
        // The start and end arguments change the searched window, so the
        // source declines and the fallback computes it.
        let source = "print('abc'.find('a', 1))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_str_strip_variants() {
        let source = "print('  x '.strip())\nprint('  x'.lstrip())\nprint('x  '.rstrip())\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("strip/lstrip/rstrip should be native");
        assert!(ir.contains("@rune_str_strip"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_str_strip_with_a_character_set() {
        // A character set changes the result, so the source declines and the
        // fallback computes it.
        let source = "print('x'.strip('x'))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_str_startswith_and_endswith() {
        let source = "print('hello'.startswith('he'))\nprint('hello'.endswith('lo'))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("startswith/endswith should be native");
        assert!(ir.contains("@strncmp"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_str_startswith_of_a_non_string() {
        // CPython raises TypeError for a non-string argument, so the source
        // declines instead of comparing bytes.
        let source = "print('abc'.startswith(1))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_print_of_a_list_comprehension() {
        // The comprehension result carries its count in the header slot, so
        // the printer loads it before walking the elements.
        let source = "items = [1, 2, 3]\nprint([x * 2 for x in items])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("print of a list comp should be native");
        assert!(ir.contains("lp_count"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_print_of_a_bool_list_comprehension() {
        // A bool element expression keeps the bool-ness, so the list prints
        // True and False rather than 1 and 0.
        let source = "print([x > 1 for x in [1, 2]])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("print of a bool list comp should be native");
        assert!(ir.contains("pl_is_false"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_print_of_an_unknown_list_comprehension() {
        // A call element could hand back a bool, so the list stays
        // unprintable instead of risking a wrong True for a 1.
        let source = "def f(x):\n    return x\nitems = [1]\nprint([f(x) for x in items])\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_sorted_of_an_int_list() {
        let source = "xs = [3, 1, 2]\nprint(sorted(xs))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("sorted(list) should be native-compilable");
        assert!(ir.contains("sorted_inner_shift"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_sorted_of_a_mixed_list() {
        // A mixed bool/int list has no per element bool-ness, so sorting it
        // would print numbers for True elements.
        let source = "print(sorted([True, 0]))\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_print_of_a_runtime_list() {
        // The element lives in a stack slot, so there is no folded printed
        // form; the run-time printer walks the slots instead (#195).
        let source = "a = 1\nx = [a]\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("print of a runtime list should be native");
        assert!(ir.contains("pl_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_print_of_a_divmod_tuple() {
        // `divmod` returns a tuple, so the printer uses parentheses and the
        // one element case keeps its trailing comma.
        let source = "print(divmod(7, 2))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("print of a divmod tuple should be native");
        assert!(ir.contains("pl_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_an_unhandled_raise() {
        // CPython prints a traceback with the file, the line and the source
        // text; the compiled path carries none of those, so it declines and
        // the interpreter renders the real traceback.
        let source = "raise ValueError(\"boom\")\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_declines_an_unhandled_bare_raise() {
        let source = "try:\n    raise 1\nexcept:\n    raise\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_try_no_raise() {
        let source = "x = 1\ntry:\n    x = 2\nexcept:\n    x = 3\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("try/except should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }
}
