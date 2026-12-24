//! Lexer, parser and syntax tree for the OpenSCAD language.
//!
//! The parser always returns a tree. Syntax errors are reported as [`Diagnostic`]s and parsing
//! resumes at the next statement, so an editor can keep working on incomplete source.

pub mod ast;
pub mod customizer;
mod diagnostic;
pub mod lexer;
mod parser;
mod print;
mod span;
mod symbol;

pub use diagnostic::{Diagnostic, Severity};
pub use parser::{Parsed, parse};
pub use print::{format_number, quote};
pub use span::{FileId, LineIndex, Span};
pub use symbol::Symbol;
