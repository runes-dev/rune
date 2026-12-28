mod free_0;
mod free_1;
mod impl_0;
mod impl_1;
mod impl_2;
pub use free_0::*;
pub use free_1::*;
#[cfg(test)]
mod tests;

mod value;

pub use crate::core::syntax::ast::{BinaryOp, Class, Expr, Function, Item, Stmt};
pub use std::collections::HashMap;
pub use value::*;

#[derive(Default)]
pub struct Interpreter {
    functions: HashMap<String, Function>,
    classes: HashMap<String, Class>,
    /// Default parameter values, evaluated when the def runs.
    defaults: HashMap<String, Vec<Option<Value>>>,
    /// Default parameter values of methods, by class and method name.
    method_defaults: HashMap<(String, String), Vec<Option<Value>>>,
    /// Class level attributes, evaluated when the class statement runs.
    class_attributes: HashMap<String, Vec<(String, Value)>>,
    /// Caller scopes for global statements, innermost last.
    global_source: Vec<HashMap<String, Value>>,
    /// Declared global and nonlocal names of each active call.
    control_names: Vec<(Vec<String>, Vec<String>)>,
    /// The namespace of every imported module.
    modules: HashMap<String, HashMap<String, Value>>,
    /// Modules being loaded, to detect circular imports.
    loading: Vec<String>,
    /// The package of each module being loaded, for relative imports.
    packages: Vec<String>,
    /// The namespace of the module being executed, for name lookup.
    module_scope: Option<std::rc::Rc<std::cell::RefCell<HashMap<String, Value>>>>,
    output: Vec<String>,
    pending: String,
    /// The class and instance of every method being executed, for
    /// zero-argument `super()`.
    method_context: Vec<(String, Instance)>,
}
