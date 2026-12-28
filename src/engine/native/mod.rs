pub mod build;
mod gen_0;
mod gen_1;
mod gen_2;
mod gen_3;
mod gen_4;
pub mod ir;
#[cfg(test)]
mod tests;

pub use crate::core::syntax::ast::{BinaryOp, Class, Expr, Function, Item, Stmt};
pub use ir::*;
pub use std::collections::HashMap;

pub fn emit_ir(items: &[Item]) -> String {
    let mut generator = Generator::default();
    generator.module(items)
}

pub static PANIC_HOOK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
pub enum CgValue {
    Int(String),
    /// An i64 that holds 0 or 1 and prints as `False` or `True`.
    Bool(String),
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
}

#[derive(Clone, Copy, PartialEq)]
pub enum PointerReturn {
    Text,
    List,
}

impl CgValue {
    pub fn as_int(&self) -> String {
        match self {
            CgValue::Int(value) => value.clone(),
            CgValue::Bool(value) => value.clone(),
            _ => panic!("expected int value in codegen"),
        }
    }

    pub fn llvm_type(&self) -> &'static str {
        match self {
            CgValue::Int(_) | CgValue::Bool(_) => "i64",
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
    pub fn operand(&self) -> String {
        match self {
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
    pub fn with_register(&self, register: String) -> CgValue {
        let value = format!("%{register}");
        match self {
            CgValue::Int(_) => CgValue::Int(value),
            CgValue::Bool(_) => CgValue::Bool(value),
            CgValue::Float(_) => CgValue::Float(value),
            CgValue::Str(_) | CgValue::StrPtr(_) => CgValue::StrPtr(value),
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
    pub fn phi_compatible(&self, other: &CgValue) -> bool {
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

#[derive(Default)]
pub struct Generator {
    pub next: usize,
    pub str_globals: Vec<String>,
    pub signatures: HashMap<String, Vec<String>>,
    pub pointer_signatures: HashMap<String, Vec<String>>,
    pub pointer_returns: HashMap<String, PointerReturn>,
    pub classes: HashMap<String, ClassInfo>,
    pub methods: HashMap<(String, String), String>,
    /// Whether the current function emitted an overflow branch.
    pub overflow_used: bool,
    /// Active loop targets: (continue_label, break_label).
    pub loop_stack: Vec<(String, String)>,
    /// Compiled lambda functions waiting to be emitted at module level.
    pub lambdas: Vec<(String, Vec<String>)>,
    /// Stack of active exception handler labels (for simplified `raise`).
    pub handler_stack: Vec<String>,
    /// Slot holding the current exception value, so bare `raise` can re-raise it.
    pub exception_slot: Option<String>,
    /// Nested functions lifted to module level: (synthetic name, function).
    pub nested_functions: Vec<(String, Function)>,
}

#[derive(Clone, Default)]
pub struct ClassInfo {
    pub fields: Vec<FieldInfo>,
}

#[derive(Clone)]
pub struct FieldInfo {
    pub name: String,
    pub is_string: bool,
    pub instance: Option<String>,
}

type Env = HashMap<String, CgValue>;
