//! cellforge: a spreadsheet engine written from scratch.
//!
//! Addresses, values, the formula parser, a pure evaluator and the `Sheet` model
//! with dependency tracking and incremental recalculation.
pub mod addr;
pub mod ast;
pub mod engine;
pub mod eval;
pub mod parser;
pub mod sheet;
pub mod shift;
pub mod value;

pub use addr::{CellAddr, Range};
pub use ast::Expr;
pub use engine::Engine;
pub use eval::{eval, Context};
pub use parser::{parse, ParseError};
pub use sheet::Sheet;
pub use value::{ErrorKind, Value};
