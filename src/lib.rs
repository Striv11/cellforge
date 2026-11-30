//! cellforge: a spreadsheet engine written from scratch.
//!
//! Day 1 covers addresses, values, the formula parser and a pure evaluator.
pub mod addr;
pub mod ast;
pub mod eval;
pub mod parser;
pub mod value;

pub use addr::{CellAddr, Range};
pub use ast::Expr;
pub use eval::{eval, Context};
pub use parser::{parse, ParseError};
pub use value::{ErrorKind, Value};
