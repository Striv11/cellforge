//! A1-style cell addresses and ranges.
use std::fmt;

/// Maximum supported grid size (matches common spreadsheet limits).
pub const MAX_COLS: u32 = 16_384;
pub const MAX_ROWS: u32 = 1_048_576;

/// Zero-based cell address with absolute-reference flags (`$A$1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellAddr {
    pub row: u32,
    pub col: u32,
    pub abs_row: bool,
    pub abs_col: bool,
}

impl CellAddr {
    pub fn new(row: u32, col: u32) -> Self {
        CellAddr {
            row,
            col,
            abs_row: false,
            abs_col: false,
        }
    }

    /// Parses `A1`, `$B$7`, `aa10`. Returns `None` for anything else or when out of bounds.
    pub fn parse(s: &str) -> Option<CellAddr> {
        let b = s.as_bytes();
        let mut i = 0;
        let abs_col = b.get(i) == Some(&b'$');
        if abs_col {
            i += 1;
        }
        let start = i;
        let mut col: u64 = 0;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            col = col * 26 + (b[i].to_ascii_uppercase() - b'A' + 1) as u64;
            if col > MAX_COLS as u64 {
                return None;
            }
            i += 1;
        }
        if i == start {
            return None;
        }
        let abs_row = b.get(i) == Some(&b'$');
        if abs_row {
            i += 1;
        }
        let ds = i;
        let mut row: u64 = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            row = row * 10 + (b[i] - b'0') as u64;
            if row > MAX_ROWS as u64 {
                return None;
            }
            i += 1;
        }
        if i == ds || i != b.len() || row == 0 {
            return None;
        }
        Some(CellAddr {
            row: row as u32 - 1,
            col: col as u32 - 1,
            abs_row,
            abs_col,
        })
    }

    /// Column letters for a zero-based column index (0 -> "A", 26 -> "AA").
    pub fn col_name(mut col: u32) -> String {
        let mut out = Vec::new();
        loop {
            out.push(b'A' + (col % 26) as u8);
            if col < 26 {
                break;
            }
            col = col / 26 - 1;
        }
        out.reverse();
        String::from_utf8(out).unwrap()
    }
}

impl fmt::Display for CellAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}{}{}",
            if self.abs_col { "$" } else { "" },
            CellAddr::col_name(self.col),
            if self.abs_row { "$" } else { "" },
            self.row + 1
        )
    }
}

/// Inclusive rectangular range, normalised so `start <= end` on both axes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: CellAddr,
    pub end: CellAddr,
}

impl Range {
    pub fn new(a: CellAddr, b: CellAddr) -> Self {
        let start = CellAddr {
            row: a.row.min(b.row),
            col: a.col.min(b.col),
            ..a
        };
        let end = CellAddr {
            row: a.row.max(b.row),
            col: a.col.max(b.col),
            ..b
        };
        Range { start, end }
    }

    pub fn cell_count(&self) -> u64 {
        (self.end.row - self.start.row + 1) as u64 * (self.end.col - self.start.col + 1) as u64
    }

    /// Iterates cells row-major.
    pub fn cells(&self) -> impl Iterator<Item = CellAddr> + '_ {
        (self.start.row..=self.end.row)
            .flat_map(move |r| (self.start.col..=self.end.col).map(move |c| CellAddr::new(r, c)))
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.start, self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints() {
        let a = CellAddr::parse("$B$7").unwrap();
        assert_eq!((a.row, a.col, a.abs_row, a.abs_col), (6, 1, true, true));
        assert_eq!(a.to_string(), "$B$7");
        assert_eq!(CellAddr::parse("aa10").unwrap().to_string(), "AA10");
    }

    #[test]
    fn rejects_bad() {
        for s in ["", "A", "1", "A0", "A1B", "XFE1", "A1048577", "$", "A$"] {
            assert!(CellAddr::parse(s).is_none(), "{s}");
        }
        assert!(CellAddr::parse("XFD1048576").is_some());
    }

    #[test]
    fn column_names_roundtrip() {
        for c in [0, 1, 25, 26, 27, 51, 52, 701, 702, 16_383] {
            let n = CellAddr::col_name(c);
            assert_eq!(CellAddr::parse(&format!("{n}1")).unwrap().col, c, "{n}");
        }
    }

    #[test]
    fn range_normalises() {
        let r = Range::new(
            CellAddr::parse("C3").unwrap(),
            CellAddr::parse("A1").unwrap(),
        );
        assert_eq!(r.to_string(), "A1:C3");
        assert_eq!(r.cell_count(), 9);
        assert_eq!(r.cells().count(), 9);
    }
}
