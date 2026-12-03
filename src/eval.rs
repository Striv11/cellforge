//! Pure expression evaluator. Cell lookup is delegated to a [`Context`].
use crate::addr::{CellAddr, Range};
use crate::ast::{BinOp, Expr, UnOp};
use crate::value::{ErrorKind, Value};
use std::cmp::Ordering;

/// Supplies cell values to the evaluator.
pub trait Context {
    fn cell(&self, addr: CellAddr) -> Value;
}

/// Evaluates an expression. Errors are values (`Value::Error`), never panics.
pub fn eval(expr: &Expr, ctx: &dyn Context) -> Value {
    match expr {
        Expr::Number(n) => Value::Number(*n),
        Expr::Text(s) => Value::Text(s.clone()),
        Expr::Bool(b) => Value::Bool(*b),
        Expr::Cell(a) => ctx.cell(*a),
        // A bare range outside a function has no implicit-intersection support yet.
        Expr::Range(_) => Value::Error(ErrorKind::Value),
        Expr::Unary(op, e) => unary(*op, eval(e, ctx)),
        Expr::Binary(op, a, b) => binary(*op, eval(a, ctx), eval(b, ctx)),
        Expr::Call(name, args) => call(name, args, ctx),
    }
}

fn num(r: Result<f64, ErrorKind>) -> Value {
    match r {
        Ok(n) if n.is_finite() => Value::Number(n),
        Ok(_) => Value::Error(ErrorKind::Num),
        Err(e) => Value::Error(e),
    }
}

fn unary(op: UnOp, v: Value) -> Value {
    match op {
        UnOp::Plus => v,
        UnOp::Neg => num(v.to_number().map(|n| -n)),
        UnOp::Percent => num(v.to_number().map(|n| n / 100.0)),
    }
}

fn binary(op: BinOp, a: Value, b: Value) -> Value {
    use BinOp::*;
    if let Value::Error(e) = a {
        return Value::Error(e);
    }
    if let Value::Error(e) = b {
        return Value::Error(e);
    }
    match op {
        Add | Sub | Mul | Div | Pow => {
            let (x, y) = match (a.to_number(), b.to_number()) {
                (Ok(x), Ok(y)) => (x, y),
                (Err(e), _) | (_, Err(e)) => return Value::Error(e),
            };
            match op {
                Add => num(Ok(x + y)),
                Sub => num(Ok(x - y)),
                Mul => num(Ok(x * y)),
                Div if y == 0.0 => Value::Error(ErrorKind::Div0),
                Div => num(Ok(x / y)),
                _ => num(Ok(x.powf(y))),
            }
        }
        Concat => Value::Text(format!("{a}{b}")),
        Eq | Ne | Lt | Le | Gt | Ge => {
            let ord = compare(&a, &b);
            Value::Bool(match op {
                Eq => ord == Ordering::Equal,
                Ne => ord != Ordering::Equal,
                Lt => ord == Ordering::Less,
                Le => ord != Ordering::Greater,
                Gt => ord == Ordering::Greater,
                _ => ord != Ordering::Less,
            })
        }
    }
}

/// Spreadsheet ordering: numbers < text < booleans; text compares case-insensitively;
/// empty acts as 0 / "" / FALSE depending on the other side.
fn compare(a: &Value, b: &Value) -> Ordering {
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Number(_) | Value::Empty => 0,
            Value::Text(_) => 1,
            _ => 2,
        }
    }
    match (a, b) {
        (Value::Empty, Value::Text(t)) => return "".cmp(&t.to_lowercase()),
        (Value::Text(t), Value::Empty) => return t.to_lowercase().as_str().cmp(""),
        (Value::Empty, Value::Bool(x)) => return false.cmp(x),
        (Value::Bool(x), Value::Empty) => return x.cmp(&false),
        _ => {}
    }
    if rank(a) != rank(b) {
        return rank(a).cmp(&rank(b));
    }
    match (a, b) {
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ => {
            let x = a.to_number().unwrap_or(0.0);
            let y = b.to_number().unwrap_or(0.0);
            x.partial_cmp(&y).unwrap_or(Ordering::Equal)
        }
    }
}

/// Flattens arguments: ranges expand to their cells; `from_range` marks values that
/// came from a range (functions like SUM skip text there but reject it as a direct argument).
fn collect(args: &[Expr], ctx: &dyn Context) -> Vec<(Value, bool)> {
    let mut out = Vec::new();
    for a in args {
        match a {
            Expr::Range(r) => out.extend(range_values(r, ctx).into_iter().map(|v| (v, true))),
            e => out.push((eval(e, ctx), false)),
        }
    }
    out
}

fn range_values(r: &Range, ctx: &dyn Context) -> Vec<Value> {
    r.cells().map(|c| ctx.cell(c)).collect()
}

/// Numbers for aggregate functions. First error wins.
fn numbers(args: &[Expr], ctx: &dyn Context) -> Result<Vec<f64>, ErrorKind> {
    let mut out = Vec::new();
    for (v, from_range) in collect(args, ctx) {
        match v {
            Value::Error(e) => return Err(e),
            Value::Number(n) => out.push(n),
            Value::Empty => {}
            Value::Bool(_) | Value::Text(_) if from_range => {}
            other => out.push(other.to_number()?),
        }
    }
    Ok(out)
}

fn arity(args: &[Expr], min: usize, max: usize) -> Option<Value> {
    (args.len() < min || args.len() > max).then_some(Value::Error(ErrorKind::Value))
}

fn call(name: &str, args: &[Expr], ctx: &dyn Context) -> Value {
    match name {
        "SUM" | "AVERAGE" | "MIN" | "MAX" | "COUNT" => {
            let ns = match numbers(args, ctx) {
                Ok(n) => n,
                Err(e) => return Value::Error(e),
            };
            match name {
                "SUM" => num(Ok(ns.iter().sum())),
                "COUNT" => Value::Number(ns.len() as f64),
                _ if ns.is_empty() && name == "AVERAGE" => Value::Error(ErrorKind::Div0),
                "AVERAGE" => num(Ok(ns.iter().sum::<f64>() / ns.len() as f64)),
                "MIN" => Value::Number(ns.iter().cloned().reduce(f64::min).unwrap_or(0.0)),
                _ => Value::Number(ns.iter().cloned().reduce(f64::max).unwrap_or(0.0)),
            }
        }
        "IF" => {
            if let Some(e) = arity(args, 2, 3) {
                return e;
            }
            match eval(&args[0], ctx).to_bool() {
                Ok(true) => eval(&args[1], ctx),
                Ok(false) => args.get(2).map_or(Value::Bool(false), |e| eval(e, ctx)),
                Err(e) => Value::Error(e),
            }
        }
        "AND" | "OR" => {
            if args.is_empty() {
                return Value::Error(ErrorKind::Value);
            }
            let mut acc = name == "AND";
            for (v, from_range) in collect(args, ctx) {
                if from_range && matches!(v, Value::Text(_) | Value::Empty) {
                    continue;
                }
                match v.to_bool() {
                    Ok(b) => acc = if name == "AND" { acc && b } else { acc || b },
                    Err(e) => return Value::Error(e),
                }
            }
            Value::Bool(acc)
        }
        "NOT" => {
            if let Some(e) = arity(args, 1, 1) {
                return e;
            }
            match eval(&args[0], ctx).to_bool() {
                Ok(b) => Value::Bool(!b),
                Err(e) => Value::Error(e),
            }
        }
        "ABS" => {
            if let Some(e) = arity(args, 1, 1) {
                return e;
            }
            num(eval(&args[0], ctx).to_number().map(f64::abs))
        }
        "ROUND" => {
            if let Some(e) = arity(args, 1, 2) {
                return e;
            }
            let x = eval(&args[0], ctx).to_number();
            let d = args.get(1).map_or(Ok(0.0), |e| eval(e, ctx).to_number());
            match (x, d) {
                (Ok(x), Ok(d)) => {
                    let d = d.trunc().clamp(-300.0, 300.0) as i32;
                    let f = 10f64.powi(d);
                    num(Ok((x * f).round() / f))
                }
                (Err(e), _) | (_, Err(e)) => Value::Error(e),
            }
        }
        "CONCAT" => {
            let mut s = String::new();
            for (v, _) in collect(args, ctx) {
                match v.to_text() {
                    Ok(t) => s.push_str(&t),
                    Err(e) => return Value::Error(e),
                }
            }
            Value::Text(s)
        }
        "LEN" => {
            if let Some(e) = arity(args, 1, 1) {
                return e;
            }
            match eval(&args[0], ctx).to_text() {
                Ok(t) => Value::Number(t.chars().count() as f64),
                Err(e) => Value::Error(e),
            }
        }
        "IFERROR" => {
            if let Some(e) = arity(args, 2, 2) {
                return e;
            }
            match eval(&args[0], ctx) {
                Value::Error(_) => eval(&args[1], ctx),
                v => v,
            }
        }
        "COUNTIF" | "SUMIF" => {
            // COUNTIF(range, crit); SUMIF(range, crit, [sum_range]) (sum_range aligned by offset).
            let (lo, hi) = if name == "COUNTIF" { (2, 2) } else { (2, 3) };
            if let Some(e) = arity(args, lo, hi) {
                return e;
            }
            let Expr::Range(r) = &args[0] else {
                return Value::Error(ErrorKind::Value);
            };
            let crit = match eval(&args[1], ctx) {
                Value::Error(e) => return Value::Error(e),
                c => Criterion::new(&c),
            };
            let sum_start = match args.get(2) {
                None => None,
                Some(Expr::Range(sr)) => Some(sr.start),
                Some(_) => return Value::Error(ErrorKind::Value),
            };
            let (mut count, mut total) = (0.0, 0.0);
            for c in r.cells() {
                let v = ctx.cell(c);
                if !crit.matches(&v) {
                    continue;
                }
                count += 1.0;
                let target = match sum_start {
                    None => v,
                    Some(s) => {
                        let row = s.row + (c.row - r.start.row);
                        let col = s.col + (c.col - r.start.col);
                        if row >= crate::addr::MAX_ROWS || col >= crate::addr::MAX_COLS {
                            continue;
                        }
                        ctx.cell(CellAddr::new(row, col))
                    }
                };
                match target {
                    Value::Error(e) if name == "SUMIF" => return Value::Error(e),
                    Value::Number(n) => total += n,
                    _ => {}
                }
            }
            num(Ok(if name == "COUNTIF" { count } else { total }))
        }
        "INDEX" => {
            // INDEX(range, row, [col]); a one-row range accepts a single index as the column.
            if let Some(e) = arity(args, 2, 3) {
                return e;
            }
            let Expr::Range(r) = &args[0] else {
                return Value::Error(ErrorKind::Value);
            };
            let idx = |e: &Expr| eval(e, ctx).to_number().map(|n| n.trunc());
            let (mut row, mut col) = match (idx(&args[1]), args.get(2).map(idx)) {
                (Ok(a), None) => (a, 1.0),
                (Ok(a), Some(Ok(b))) => (a, b),
                (Err(e), _) | (_, Some(Err(e))) => return Value::Error(e),
            };
            let (h, w) = (
                (r.end.row - r.start.row + 1) as f64,
                (r.end.col - r.start.col + 1) as f64,
            );
            if args.len() == 2 && h == 1.0 {
                (row, col) = (1.0, row);
            }
            if row < 1.0 || col < 1.0 || row > h || col > w {
                return Value::Error(ErrorKind::Ref);
            }
            let v = ctx.cell(CellAddr::new(
                r.start.row + row as u32 - 1,
                r.start.col + col as u32 - 1,
            ));
            if v == Value::Empty {
                Value::Number(0.0)
            } else {
                v
            }
        }
        "MATCH" => {
            // MATCH(value, range, [type]) over a single row or column; type 0 exact (default 1 = largest <=).
            if let Some(e) = arity(args, 2, 3) {
                return e;
            }
            let Expr::Range(r) = &args[1] else {
                return Value::Error(ErrorKind::Value);
            };
            if r.start.row != r.end.row && r.start.col != r.end.col {
                return Value::Error(ErrorKind::Na);
            }
            let needle = eval(&args[0], ctx);
            if let Value::Error(e) = needle {
                return Value::Error(e);
            }
            let kind = match args.get(2).map_or(Ok(1.0), |e| eval(e, ctx).to_number()) {
                Ok(k) => k,
                Err(e) => return Value::Error(e),
            };
            match match_position(&needle, r, kind, ctx) {
                Some(i) => Value::Number((i + 1) as f64),
                None => Value::Error(ErrorKind::Na),
            }
        }
        "VLOOKUP" => {
            // VLOOKUP(value, table, col_index, [approximate=TRUE])
            if let Some(e) = arity(args, 3, 4) {
                return e;
            }
            let Expr::Range(r) = &args[1] else {
                return Value::Error(ErrorKind::Value);
            };
            let needle = eval(&args[0], ctx);
            if let Value::Error(e) = needle {
                return Value::Error(e);
            }
            let col = match eval(&args[2], ctx).to_number() {
                Ok(n) => n.trunc(),
                Err(e) => return Value::Error(e),
            };
            let approx = match args.get(3).map_or(Ok(true), |e| eval(e, ctx).to_bool()) {
                Ok(b) => b,
                Err(e) => return Value::Error(e),
            };
            if col < 1.0 || col > (r.end.col - r.start.col + 1) as f64 {
                return Value::Error(ErrorKind::Ref);
            }
            let key_col = Range::new(r.start, CellAddr::new(r.end.row, r.start.col));
            match match_position(&needle, &key_col, if approx { 1.0 } else { 0.0 }, ctx) {
                Some(i) => match ctx.cell(CellAddr::new(
                    r.start.row + i as u32,
                    r.start.col + col as u32 - 1,
                )) {
                    Value::Empty => Value::Number(0.0),
                    v => v,
                },
                None => Value::Error(ErrorKind::Na),
            }
        }
        _ => Value::Error(ErrorKind::Name),
    }
}

/// Parsed COUNTIF/SUMIF criterion: optional operator prefix plus an operand.
struct Criterion {
    op: BinOp,
    operand: Value,
}

impl Criterion {
    fn new(c: &Value) -> Self {
        let Value::Text(t) = c else {
            return Criterion {
                op: BinOp::Eq,
                operand: c.clone(),
            };
        };
        let (op, rest) = [
            ("<=", BinOp::Le),
            (">=", BinOp::Ge),
            ("<>", BinOp::Ne),
            ("<", BinOp::Lt),
            (">", BinOp::Gt),
            ("=", BinOp::Eq),
        ]
        .iter()
        .find_map(|(p, o)| t.strip_prefix(p).map(|r| (*o, r)))
        .unwrap_or((BinOp::Eq, t.as_str()));
        let operand = match rest.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => Value::Number(n),
            _ => match rest.to_ascii_uppercase().as_str() {
                "TRUE" => Value::Bool(true),
                "FALSE" => Value::Bool(false),
                _ => Value::Text(rest.to_string()),
            },
        };
        Criterion { op, operand }
    }

    fn matches(&self, v: &Value) -> bool {
        // Like Excel, criteria only match cells of the same type (so "5" matches 5 but not text "a").
        let same_type = matches!(
            (v, &self.operand),
            (Value::Number(_), Value::Number(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::Bool(_), Value::Bool(_))
        );
        if !same_type {
            return self.op == BinOp::Ne && !matches!(v, Value::Error(_));
        }
        compare_op(self.op, v, &self.operand)
    }
}

fn compare_op(op: BinOp, a: &Value, b: &Value) -> bool {
    let ord = compare(a, b);
    match op {
        BinOp::Eq => ord == Ordering::Equal,
        BinOp::Ne => ord != Ordering::Equal,
        BinOp::Lt => ord == Ordering::Less,
        BinOp::Le => ord != Ordering::Greater,
        BinOp::Gt => ord == Ordering::Greater,
        _ => ord != Ordering::Less,
    }
}

/// Zero-based position of `needle` in a one-dimensional range. `kind == 0` is exact;
/// otherwise the last value `<= needle` in ascending data (cells of other types are skipped).
fn match_position(needle: &Value, r: &Range, kind: f64, ctx: &dyn Context) -> Option<usize> {
    let same_type = |v: &Value| {
        matches!(
            (v, needle),
            (Value::Number(_), Value::Number(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::Bool(_), Value::Bool(_))
        )
    };
    let mut best = None;
    for (i, c) in r.cells().enumerate() {
        let v = ctx.cell(c);
        if !same_type(&v) {
            continue;
        }
        let ord = compare(&v, needle);
        if kind == 0.0 {
            if ord == Ordering::Equal {
                return Some(i);
            }
        } else if kind > 0.0 {
            if ord == Ordering::Greater {
                break;
            }
            best = Some(i);
        } else if ord == Ordering::Less {
            break;
        } else {
            best = Some(i);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;
    use std::collections::HashMap;

    struct Grid(HashMap<CellAddr, Value>);
    impl Context for Grid {
        fn cell(&self, a: CellAddr) -> Value {
            self.0
                .get(&CellAddr::new(a.row, a.col))
                .cloned()
                .unwrap_or(Value::Empty)
        }
    }

    fn grid() -> Grid {
        let mut m = HashMap::new();
        let mut put = |a: &str, v: Value| {
            let a = CellAddr::parse(a).unwrap();
            m.insert(CellAddr::new(a.row, a.col), v);
        };
        put("A1", Value::Number(1.0));
        put("A2", Value::Number(2.0));
        put("A3", Value::Number(3.0));
        put("B1", Value::Text("hi".into()));
        put("B2", Value::Error(ErrorKind::Ref));
        put("C1", Value::Text("7".into()));
        Grid(m)
    }

    fn ev(s: &str) -> Value {
        eval(&parse(s).unwrap(), &grid())
    }
    fn n(x: f64) -> Value {
        Value::Number(x)
    }

    #[test]
    fn arithmetic() {
        assert_eq!(ev("1+2*3"), n(7.0));
        assert_eq!(ev("-2^2"), n(4.0));
        assert_eq!(ev("2^3^2"), n(64.0));
        assert_eq!(ev("50%*8"), n(4.0));
        assert_eq!(ev("A1+A2+A3"), n(6.0));
        assert_eq!(ev("C1+1"), n(8.0));
    }

    #[test]
    fn errors_propagate() {
        assert_eq!(ev("1/0"), Value::Error(ErrorKind::Div0));
        assert_eq!(ev("B1+1"), Value::Error(ErrorKind::Value));
        assert_eq!(ev("B2+1"), Value::Error(ErrorKind::Ref));
        assert_eq!(ev("SUM(A1:B2)"), Value::Error(ErrorKind::Ref));
        assert_eq!(ev("NOPE(1)"), Value::Error(ErrorKind::Name));
        assert_eq!(ev("(-8)^0.5"), Value::Error(ErrorKind::Num));
        assert_eq!(ev("10^400"), Value::Error(ErrorKind::Num));
    }

    #[test]
    fn aggregates() {
        assert_eq!(ev("SUM(A1:A3)"), n(6.0));
        assert_eq!(ev("SUM(A1:A3, 10)"), n(16.0));
        assert_eq!(ev("SUM(B1, 1)"), Value::Error(ErrorKind::Value));
        assert_eq!(ev("SUM(A1:C1)"), n(1.0));
        assert_eq!(ev("AVERAGE(A1:A3)"), n(2.0));
        assert_eq!(ev("AVERAGE(D1:D3)"), Value::Error(ErrorKind::Div0));
        assert_eq!(ev("MIN(A1:A3)"), n(1.0));
        assert_eq!(ev("MAX(A1:A3, 9)"), n(9.0));
        assert_eq!(ev("MIN(D1:D3)"), n(0.0));
        assert_eq!(ev("COUNT(A1:C1)"), n(1.0));
    }

    #[test]
    fn logic_and_compare() {
        assert_eq!(ev("IF(A1<A2,\"y\",\"n\")"), Value::Text("y".into()));
        assert_eq!(ev("IF(FALSE,1)"), Value::Bool(false));
        assert_eq!(ev("AND(A1>0,A2>0)"), Value::Bool(true));
        assert_eq!(ev("OR(A1>5,A2>5)"), Value::Bool(false));
        assert_eq!(ev("NOT(A1=1)"), Value::Bool(false));
        assert_eq!(ev("\"abc\"=\"ABC\""), Value::Bool(true));
        assert_eq!(ev("\"a\">5"), Value::Bool(true));
        assert_eq!(ev("D1=0"), Value::Bool(true));
        assert_eq!(ev("D1=\"\""), Value::Bool(true));
        assert_eq!(ev("1<>2"), Value::Bool(true));
    }

    #[test]
    fn text_and_misc() {
        assert_eq!(ev("\"a\"&1&TRUE"), Value::Text("a1TRUE".into()));
        assert_eq!(ev("CONCAT(B1,\"-\",A1:A2)"), Value::Text("hi-12".into()));
        assert_eq!(ev("LEN(B1)"), n(2.0));
        assert_eq!(ev("ABS(-3)"), n(3.0));
        assert_eq!(ev("ROUND(2.567,2)"), n(2.57));
        assert_eq!(ev("ROUND(1234,-2)"), n(1200.0));
        assert_eq!(ev("ABS(1,2)"), Value::Error(ErrorKind::Value));
        assert_eq!(ev("A1:A2"), Value::Error(ErrorKind::Value));
    }

    #[test]
    fn lookup_and_conditional_functions() {
        let e = |s: &str| ev(s);
        assert_eq!(e("IFERROR(1/0, \"x\")"), Value::Text("x".into()));
        assert_eq!(e("IFERROR(5, 1/0)"), n(5.0));
        assert_eq!(e("COUNTIF(A1:A3, \">1\")"), n(2.0));
        assert_eq!(e("COUNTIF(A1:A3, 2)"), n(1.0));
        assert_eq!(e("COUNTIF(A1:C1, \"HI\")"), n(1.0));
        assert_eq!(e("COUNTIF(A1:A3, \"<>2\")"), n(2.0));
        assert_eq!(e("SUMIF(A1:A3, \">=2\")"), n(5.0));
        assert_eq!(e("SUMIF(A1:A3, \">=2\", A2:A4)"), n(3.0));
        assert_eq!(e("INDEX(A1:A3, 2)"), n(2.0));
        assert_eq!(e("INDEX(A1:C1, 2)"), Value::Text("hi".into()));
        assert_eq!(e("INDEX(A1:C3, 3, 1)"), n(3.0));
        assert_eq!(e("INDEX(A1:C3, 4, 1)"), Value::Error(ErrorKind::Ref));
        assert_eq!(e("MATCH(2, A1:A3, 0)"), n(2.0));
        assert_eq!(e("MATCH(2.5, A1:A3)"), n(2.0));
        assert_eq!(e("MATCH(9, A1:A3, 0)"), Value::Error(ErrorKind::Na));
        assert_eq!(e("MATCH(0, A1:A3)"), Value::Error(ErrorKind::Na));
        assert_eq!(e("MATCH(\"HI\", A1:C1, 0)"), n(2.0));
        assert_eq!(
            e("VLOOKUP(2, A1:B3, 2, FALSE)"),
            Value::Error(ErrorKind::Ref)
        );
        assert_eq!(e("VLOOKUP(1, A1:B3, 2, FALSE)"), Value::Text("hi".into()));
        assert_eq!(
            e("VLOOKUP(7, A1:B3, 2, FALSE)"),
            Value::Error(ErrorKind::Na)
        );
        assert_eq!(e("VLOOKUP(2, A1:B3, 3)"), Value::Error(ErrorKind::Ref));
        assert_eq!(Value::Error(ErrorKind::Na).to_string(), "#N/A");
    }
}
