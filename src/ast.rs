//! Formula syntax tree.
use crate::addr::{CellAddr, Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Plus,
    Percent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    Text(String),
    Bool(bool),
    Cell(CellAddr),
    Range(Range),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

impl Expr {
    /// Every cell address this expression reads (ranges are returned as ranges).
    pub fn references(&self) -> (Vec<CellAddr>, Vec<Range>) {
        let (mut cells, mut ranges) = (Vec::new(), Vec::new());
        self.collect(&mut cells, &mut ranges);
        (cells, ranges)
    }

    fn collect(&self, cells: &mut Vec<CellAddr>, ranges: &mut Vec<Range>) {
        match self {
            Expr::Cell(a) => cells.push(*a),
            Expr::Range(r) => ranges.push(*r),
            Expr::Unary(_, e) => e.collect(cells, ranges),
            Expr::Binary(_, a, b) => {
                a.collect(cells, ranges);
                b.collect(cells, ranges);
            }
            Expr::Call(_, args) => args.iter().for_each(|e| e.collect(cells, ranges)),
            _ => {}
        }
    }
}
