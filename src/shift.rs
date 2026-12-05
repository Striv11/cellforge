//! Relative-reference shifting for copy/paste and fill.
//!
//! Works on formula text rather than the AST so the user's spelling (case, spacing,
//! `$` markers) is preserved exactly. Absolute parts (`$A$1`) stay fixed.
use crate::addr::{CellAddr, MAX_COLS, MAX_ROWS};

/// Shifts every relative reference in `input` by `(drow, dcol)`. Non-formulas (not
/// starting with `=`) are returned unchanged. Errors if a reference would leave the grid.
pub fn shift_formula(input: &str, drow: i64, dcol: i64) -> Result<String, String> {
    if !input.starts_with('=') {
        return Ok(input.to_string());
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            // String literal; `""` is an escaped quote and simply re-enters this branch.
            out.push(c);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                i += 1;
                if chars[i - 1] == '"' {
                    break;
                }
            }
        } else if c.is_ascii_digit() || c == '.' {
            // Numeric literal such as `1E5`: never an address.
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '.') {
                out.push(chars[i]);
                i += 1;
            }
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '$' | '.'))
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let is_call = chars[i..].iter().find(|c| !c.is_whitespace()) == Some(&'(');
            match CellAddr::parse(&word) {
                Some(a) if !is_call => out.push_str(&shift_addr(a, drow, dcol, &word)?),
                _ => out.push_str(&word),
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    Ok(out)
}

fn shift_addr(mut a: CellAddr, drow: i64, dcol: i64, word: &str) -> Result<String, String> {
    if !a.abs_row {
        let r = a.row as i64 + drow;
        if !(0..MAX_ROWS as i64).contains(&r) {
            return Err(format!("{word} moves off the grid"));
        }
        a.row = r as u32;
    }
    if !a.abs_col {
        let c = a.col as i64 + dcol;
        if !(0..MAX_COLS as i64).contains(&c) {
            return Err(format!("{word} moves off the grid"));
        }
        a.col = c as u32;
    }
    Ok(a.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_relative_only() {
        assert_eq!(
            shift_formula("=A1+$B$2+$C3+D$4", 1, 2).unwrap(),
            "=C2+$B$2+$C4+F$4"
        );
    }

    #[test]
    fn ranges_functions_and_literals() {
        assert_eq!(
            shift_formula("=SUM(A1:B2)*1E5+LOG10(3)", 2, 0).unwrap(),
            "=SUM(A3:B4)*1E5+LOG10(3)"
        );
        assert_eq!(
            shift_formula("=\"A1\"&A1&\"x\"\"A1\"", 1, 0).unwrap(),
            "=\"A1\"&A2&\"x\"\"A1\""
        );
    }

    #[test]
    fn plain_values_unchanged_and_negative_shifts() {
        assert_eq!(shift_formula("A1", 5, 5).unwrap(), "A1");
        assert_eq!(shift_formula("=C3", -2, -2).unwrap(), "=A1");
    }

    #[test]
    fn off_grid_is_an_error() {
        assert!(shift_formula("=A1", -1, 0).is_err());
        assert!(shift_formula("=XFD1", 0, 1).is_err());
        assert!(shift_formula("=$A$1", -1, -1).is_ok());
    }
}
