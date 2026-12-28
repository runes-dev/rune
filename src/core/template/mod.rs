//! Parses element templates in rune source.
//!
//! An element expression is scanned from the raw source, lowered to the
//! neutral IR of [`crate::core::element`], and replaced by a marker expression.
//! The Python parser then reads ordinary Python, and the marker becomes an
//! [`crate::core::syntax::ast::Expr::Element`].
//!
//! A `<` that does not start a complete element is left alone, so a
//! comparison such as `n < 2` keeps its Python meaning.

use crate::core::element::{Attribute, AttributeValue, Node, Position};

pub mod normalize;
pub mod scanner;
#[cfg(test)]
mod tests;
pub mod tidy;

/// The source with every element replaced by a marker, and the lowered
/// templates in marker order.
#[derive(Debug, Default)]
pub struct Extracted {
    pub source: String,
    pub templates: Vec<Vec<Node>>,
    pub raw: Vec<String>,
}

/// Replaces every element expression with `__rune_element_<n>__(0)`.
pub fn extract(source: &str) -> Extracted {
    let mut scanner = Scanner::new(source);
    let mut templates = Vec::new();
    let mut raw = Vec::new();
    let mut output = String::new();
    while let Some(character) = scanner.peek() {
        match character {
            '#' => scanner.copy_comment(&mut output),
            '"' | '\'' => scanner.copy_string(&mut output),
            '<' => {
                let saved = scanner.index;
                match scanner.tag() {
                    Some(nodes) => {
                        output.push_str(&marker(templates.len()));
                        templates.push(nodes);
                        raw.push(source[saved..scanner.index].to_string());
                    }
                    None => {
                        scanner.index = saved + 1;
                        output.push('<');
                    }
                }
            }
            _ => {
                output.push(character);
                scanner.index += character.len_utf8();
            }
        }
    }
    Extracted {
        source: output,
        templates,
        raw,
    }
}

pub fn marker(index: usize) -> String {
    format!("__rune_element_{index}__(0)")
}

pub use normalize::*;
pub use scanner::Scanner;
pub use tidy::{tidy, tidy_at};
