use super::*;
use crate::core::syntax::parser;

fn lines(source: &str) -> Vec<String> {
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    interpreter.run(&items).unwrap()
}
mod part_0;
mod part_1;
