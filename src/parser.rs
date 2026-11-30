//! Hand-written lexer and precedence-climbing parser for formulas.
//!
//! Precedence (low to high): comparison, `&`, `+ -`, `* /`, `^`, unary `- +`, postfix `%`.
//! `^` is left-associative and unary minus binds tighter than `^`, as in Excel (`-2^2 = 4`).
use crate::addr::{CellAddr, Range};
use crate::ast::{BinOp, Expr, UnOp};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub pos: usize,
    pub msg: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "parse error at {}: {}", self.pos, self.msg)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    Eof,
}

const MAX_DEPTH: usize = 128;

fn lex(src: &str) -> Result<Vec<(usize, Tok)>, ParseError> {
    let chars: Vec<(usize, char)> = src.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let err = |pos, msg: &str| ParseError {
        pos,
        msg: msg.to_string(),
    };
    while i < chars.len() {
        let (pos, c) = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(|x| x.1.is_ascii_digit()))
        {
            let start = i;
            while i < chars.len() && (chars[i].1.is_ascii_digit() || chars[i].1 == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i].1 == 'e' || chars[i].1 == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j].1 == '+' || chars[j].1 == '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].1.is_ascii_digit() {
                    while j < chars.len() && chars[j].1.is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            let text: String = chars[start..i].iter().map(|x| x.1).collect();
            let n = text
                .parse::<f64>()
                .map_err(|_| err(pos, "invalid number"))?;
            out.push((pos, Tok::Num(n)));
        } else if c == '"' {
            i += 1;
            let mut s = String::new();
            loop {
                match chars.get(i) {
                    None => return Err(err(pos, "unterminated string")),
                    Some((_, '"')) if chars.get(i + 1).is_some_and(|x| x.1 == '"') => {
                        s.push('"');
                        i += 2;
                    }
                    Some((_, '"')) => {
                        i += 1;
                        break;
                    }
                    Some((_, ch)) => {
                        s.push(*ch);
                        i += 1;
                    }
                }
            }
            out.push((pos, Tok::Str(s)));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].1.is_alphanumeric() || matches!(chars[i].1, '_' | '$' | '.'))
            {
                i += 1;
            }
            out.push((
                pos,
                Tok::Ident(chars[start..i].iter().map(|x| x.1).collect()),
            ));
        } else {
            let two: String = chars[i..].iter().take(2).map(|x| x.1).collect();
            let op = match two.as_str() {
                "<=" => Some("<="),
                ">=" => Some(">="),
                "<>" => Some("<>"),
                _ => None,
            };
            if let Some(op) = op {
                out.push((pos, Tok::Op(op)));
                i += 2;
                continue;
            }
            let op = match c {
                '+' => "+",
                '-' => "-",
                '*' => "*",
                '/' => "/",
                '^' => "^",
                '&' => "&",
                '=' => "=",
                '<' => "<",
                '>' => ">",
                '%' => "%",
                '(' => "(",
                ')' => ")",
                ',' => ",",
                ':' => ":",
                _ => return Err(err(pos, &format!("unexpected character '{c}'"))),
            };
            out.push((pos, Tok::Op(op)));
            i += 1;
        }
    }
    out.push((src.len(), Tok::Eof));
    Ok(out)
}

struct Parser {
    toks: Vec<(usize, Tok)>,
    i: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].1
    }
    fn pos(&self) -> usize {
        self.toks[self.i].0
    }
    fn err<T>(&self, msg: impl Into<String>) -> Result<T, ParseError> {
        Err(ParseError {
            pos: self.pos(),
            msg: msg.into(),
        })
    }
    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Tok::Op(o) if *o == op) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("expression nested too deeply");
        }
        Ok(())
    }

    fn comparison(&mut self) -> Result<Expr, ParseError> {
        self.enter()?;
        let mut lhs = self.concat()?;
        loop {
            let op = match self.peek() {
                Tok::Op("=") => BinOp::Eq,
                Tok::Op("<>") => BinOp::Ne,
                Tok::Op("<") => BinOp::Lt,
                Tok::Op("<=") => BinOp::Le,
                Tok::Op(">") => BinOp::Gt,
                Tok::Op(">=") => BinOp::Ge,
                _ => break,
            };
            self.i += 1;
            let rhs = self.concat()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn concat(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.additive()?;
        while self.eat("&") {
            let rhs = self.additive()?;
            lhs = Expr::Binary(BinOp::Concat, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn additive(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.term()?;
        loop {
            let op = match self.peek() {
                Tok::Op("+") => BinOp::Add,
                Tok::Op("-") => BinOp::Sub,
                _ => return Ok(lhs),
            };
            self.i += 1;
            let rhs = self.term()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
    }

    fn term(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.power()?;
        loop {
            let op = match self.peek() {
                Tok::Op("*") => BinOp::Mul,
                Tok::Op("/") => BinOp::Div,
                _ => return Ok(lhs),
            };
            self.i += 1;
            let rhs = self.power()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
    }

    fn power(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.unary()?;
        while self.eat("^") {
            let rhs = self.unary()?;
            lhs = Expr::Binary(BinOp::Pow, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        if self.eat("-") {
            self.enter()?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Unary(UnOp::Neg, Box::new(e)));
        }
        if self.eat("+") {
            self.enter()?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Unary(UnOp::Plus, Box::new(e)));
        }
        let mut e = self.primary()?;
        while self.eat("%") {
            e = Expr::Unary(UnOp::Percent, Box::new(e));
        }
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Num(n) => {
                self.i += 1;
                Ok(Expr::Number(n))
            }
            Tok::Str(s) => {
                self.i += 1;
                Ok(Expr::Text(s))
            }
            Tok::Op("(") => {
                self.i += 1;
                let e = self.comparison()?;
                if !self.eat(")") {
                    return self.err("expected ')'");
                }
                Ok(e)
            }
            Tok::Ident(name) => {
                self.i += 1;
                if self.eat("(") {
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            args.push(self.comparison()?);
                            if self.eat(",") {
                                continue;
                            }
                            if self.eat(")") {
                                break;
                            }
                            return self.err("expected ',' or ')'");
                        }
                    }
                    return Ok(Expr::Call(name.to_ascii_uppercase(), args));
                }
                if let Some(a) = CellAddr::parse(&name) {
                    if self.eat(":") {
                        return match self.peek().clone() {
                            Tok::Ident(n2) => match CellAddr::parse(&n2) {
                                Some(b) => {
                                    self.i += 1;
                                    Ok(Expr::Range(Range::new(a, b)))
                                }
                                None => self.err("expected cell after ':'"),
                            },
                            _ => self.err("expected cell after ':'"),
                        };
                    }
                    return Ok(Expr::Cell(a));
                }
                if name.eq_ignore_ascii_case("TRUE") {
                    return Ok(Expr::Bool(true));
                }
                if name.eq_ignore_ascii_case("FALSE") {
                    return Ok(Expr::Bool(false));
                }
                Err(ParseError {
                    pos,
                    msg: format!("unknown name '{name}'"),
                })
            }
            Tok::Op(o) => self.err(format!("unexpected '{o}'")),
            Tok::Eof => self.err("unexpected end of formula"),
        }
    }
}

/// Parses formula text (without the leading `=`).
pub fn parse(src: &str) -> Result<Expr, ParseError> {
    let mut p = Parser {
        toks: lex(src)?,
        i: 0,
        depth: 0,
    };
    let e = p.comparison()?;
    if *p.peek() != Tok::Eof {
        return p.err("unexpected trailing input");
    }
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Expr {
        parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    #[test]
    fn precedence() {
        assert_eq!(
            p("1+2*3"),
            Expr::Binary(
                BinOp::Add,
                Box::new(Expr::Number(1.0)),
                Box::new(Expr::Binary(
                    BinOp::Mul,
                    Box::new(Expr::Number(2.0)),
                    Box::new(Expr::Number(3.0))
                ))
            )
        );
    }

    #[test]
    fn unary_binds_tighter_than_pow() {
        assert!(matches!(p("-2^2"), Expr::Binary(BinOp::Pow, ..)));
    }

    #[test]
    fn pow_is_left_associative() {
        match p("2^3^2") {
            Expr::Binary(BinOp::Pow, l, _) => assert!(matches!(*l, Expr::Binary(BinOp::Pow, ..))),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn refs_ranges_calls() {
        let e = p("sum(A1:B2, $C$3, 4)");
        let (cells, ranges) = e.references();
        assert_eq!(cells.len(), 1);
        assert_eq!(ranges[0].to_string(), "A1:B2");
        assert!(matches!(e, Expr::Call(ref n, ref a) if n == "SUM" && a.len() == 3));
    }

    #[test]
    fn strings_and_escapes() {
        assert_eq!(p("\"a\"\"b\""), Expr::Text("a\"b".into()));
    }

    #[test]
    fn numbers() {
        assert_eq!(p("1.5e3"), Expr::Number(1500.0));
        assert_eq!(p(".5"), Expr::Number(0.5));
        assert_eq!(
            p("50%"),
            Expr::Unary(UnOp::Percent, Box::new(Expr::Number(50.0)))
        );
    }

    #[test]
    fn errors_have_positions() {
        for (src, pos) in [
            ("1+", 2),
            ("(1", 2),
            ("1 2", 2),
            ("\"x", 0),
            ("A1:", 3),
            ("foo", 0),
            ("1 # 2", 2),
        ] {
            assert_eq!(parse(src).unwrap_err().pos, pos, "{src}");
        }
    }

    #[test]
    fn deep_nesting_is_rejected_not_crashed() {
        let s = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
        assert!(parse(&s).is_err());
        let s = "-".repeat(5000) + "1";
        assert!(parse(&s).is_err());
    }
}
