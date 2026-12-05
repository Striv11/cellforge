//! A string/integer-only facade over [`Sheet`], shaped for a JS/WASM boundary.
//!
//! Everything here uses primitive types (`u32`, `&str`, `String`, `Vec<String>`) so a
//! `wasm-bindgen` wrapper can be a one-line-per-method forward. Rows and columns are
//! zero-based; out-of-range coordinates never panic.
use crate::addr::{CellAddr, MAX_COLS, MAX_ROWS};
use crate::sheet::Sheet;
use crate::shift::shift_formula;

/// One reversible edit: the cell and its raw input before and after.
struct Edit {
    row: u32,
    col: u32,
    before: String,
    after: String,
}

/// An undo step: one or more edits applied together (e.g. a CSV import).
type Step = Vec<Edit>;

#[derive(Default)]
pub struct Engine {
    sheet: Sheet,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

const MAX_UNDO: usize = 1000;

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a cell by A1 name (`"B7"`). Returns the number of cells recomputed.
    pub fn set_cell(&mut self, a1: &str, input: &str) -> Result<u32, String> {
        let addr = CellAddr::parse(a1).ok_or_else(|| format!("bad address: {a1}"))?;
        self.set_cell_at(addr.row, addr.col, input)
    }

    /// Sets a cell by zero-based row/column. A parse error leaves the sheet unchanged.
    /// The edit is recorded for [`Engine::undo`]; a new edit clears the redo stack.
    pub fn set_cell_at(&mut self, row: u32, col: u32, input: &str) -> Result<u32, String> {
        let before = self.get_input(row, col);
        let n = self.apply(row, col, input)?;
        if before != input {
            self.push_step(vec![Edit {
                row,
                col,
                before,
                after: input.to_string(),
            }]);
        }
        Ok(n)
    }

    fn apply(&mut self, row: u32, col: u32, input: &str) -> Result<u32, String> {
        if row >= MAX_ROWS || col >= MAX_COLS {
            return Err(format!("cell out of range: row {row}, col {col}"));
        }
        self.sheet
            .set(CellAddr::new(row, col), input)
            .map(|v| v.len() as u32)
            .map_err(|e| e.to_string())
    }

    fn push_step(&mut self, step: Step) {
        self.redo.clear();
        self.undo.push(step);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    /// Reverts the last edit (or import). Returns false if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else {
            return false;
        };
        for e in step.iter().rev() {
            let _ = self.apply(e.row, e.col, &e.before);
        }
        self.redo.push(step);
        true
    }

    /// Re-applies the last undone edit. Returns false if there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else {
            return false;
        };
        for e in &step {
            let _ = self.apply(e.row, e.col, &e.after);
        }
        self.undo.push(step);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Exports raw inputs (formulas stay formulas) as RFC 4180 CSV, trimmed to the
    /// used area starting at A1. An empty sheet gives `""`.
    pub fn export_csv(&self) -> String {
        let cells = self.sheet.inputs();
        let rows = cells.iter().map(|(a, _)| a.row + 1).max().unwrap_or(0);
        let cols = cells.iter().map(|(a, _)| a.col + 1).max().unwrap_or(0);
        let mut grid = vec![vec![""; cols as usize]; rows as usize];
        for (a, input) in &cells {
            grid[a.row as usize][a.col as usize] = input;
        }
        let mut out = String::new();
        for row in grid {
            let line: Vec<String> = row.iter().map(|f| csv_quote(f)).collect();
            out.push_str(&line.join(","));
            out.push('\n');
        }
        out
    }

    /// Imports CSV with its top-left at `(row0, col0)` as a single undoable step.
    /// Fields starting with `=` are formulas. Returns the number of cells written.
    /// If any field is invalid (bad formula, out of range) nothing is changed.
    pub fn import_csv(&mut self, row0: u32, col0: u32, text: &str) -> Result<u32, String> {
        let mut step = Step::new();
        for (r, rec) in parse_csv(text).into_iter().enumerate() {
            for (c, field) in rec.into_iter().enumerate() {
                let (Some(row), Some(col)) =
                    (row0.checked_add(r as u32), col0.checked_add(c as u32))
                else {
                    return Err("csv extends past the grid".into());
                };
                let before = self.get_input(row, col);
                if before == field {
                    continue;
                }
                if let Err(e) = self.apply(row, col, &field) {
                    for e2 in step.iter().rev() {
                        let _ = self.apply(e2.row, e2.col, &e2.before);
                    }
                    return Err(format!("{}{}: {e}", CellAddr::col_name(col), row + 1));
                }
                step.push(Edit {
                    row,
                    col,
                    before,
                    after: field,
                });
            }
        }
        let n = step.len() as u32;
        if n > 0 {
            self.push_step(step);
        }
        Ok(n)
    }

    /// Copies a block of raw inputs to a new top-left corner, shifting relative
    /// references like a spreadsheet paste (`=A1` copied one row down becomes `=A2`;
    /// `$A$1` stays). Overlapping source/destination is fine. With `cut`, the source
    /// cells are cleared afterwards (references are still shifted, as a simple move).
    /// One undo step; atomic: on any error nothing changes. Returns cells written.
    #[allow(clippy::too_many_arguments)] // primitives only, for the wasm boundary
    pub fn copy_range(
        &mut self,
        row0: u32,
        col0: u32,
        rows: u32,
        cols: u32,
        dest_row: u32,
        dest_col: u32,
        cut: bool,
    ) -> Result<u32, String> {
        let end_ok = |a: u32, n: u32, max: u32| a.checked_add(n).is_some_and(|e| e <= max);
        if !end_ok(row0, rows, MAX_ROWS)
            || !end_ok(col0, cols, MAX_COLS)
            || !end_ok(dest_row, rows, MAX_ROWS)
            || !end_ok(dest_col, cols, MAX_COLS)
        {
            return Err("range extends past the grid".into());
        }
        let (dr, dc) = (dest_row as i64 - row0 as i64, dest_col as i64 - col0 as i64);
        // Read everything first so overlapping copies see the original inputs.
        let mut writes: Vec<(u32, u32, String)> = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let src = self.get_input(row0 + r, col0 + c);
                let shifted = shift_formula(&src, dr, dc).map_err(|e| {
                    format!("{}{}: {e}", CellAddr::col_name(col0 + c), row0 + r + 1)
                })?;
                writes.push((dest_row + r, dest_col + c, shifted));
            }
        }
        if cut {
            let dest = |r: u32, c: u32| {
                r >= dest_row && r < dest_row + rows && c >= dest_col && c < dest_col + cols
            };
            for r in 0..rows {
                for c in 0..cols {
                    if !dest(row0 + r, col0 + c) {
                        writes.push((row0 + r, col0 + c, String::new()));
                    }
                }
            }
        }
        let mut step = Step::new();
        for (row, col, after) in writes {
            let before = self.get_input(row, col);
            if before == after {
                continue;
            }
            if let Err(e) = self.apply(row, col, &after) {
                for e2 in step.iter().rev() {
                    let _ = self.apply(e2.row, e2.col, &e2.before);
                }
                return Err(e);
            }
            step.push(Edit {
                row,
                col,
                before,
                after,
            });
        }
        let n = step.len() as u32;
        if n > 0 {
            self.push_step(step);
        }
        Ok(n)
    }

    /// Display text of a cell (`""` when empty, `#CYCLE!` etc. for errors).
    pub fn get_display(&self, row: u32, col: u32) -> String {
        if row >= MAX_ROWS || col >= MAX_COLS {
            return String::new();
        }
        self.sheet.get(CellAddr::new(row, col)).to_string()
    }

    /// The raw text the user typed (what an editor should show), `""` when empty.
    pub fn get_input(&self, row: u32, col: u32) -> String {
        if row >= MAX_ROWS || col >= MAX_COLS {
            return String::new();
        }
        self.sheet
            .input(CellAddr::new(row, col))
            .unwrap_or("")
            .to_string()
    }

    /// Display text for a window of cells, row-major, `rows * cols` entries.
    /// Cells beyond the grid edge are returned as empty strings.
    pub fn viewport(&self, row0: u32, col0: u32, rows: u32, cols: u32) -> Vec<String> {
        let mut out = Vec::with_capacity(rows as usize * cols as usize);
        for r in 0..rows {
            for c in 0..cols {
                out.push(match (row0.checked_add(r), col0.checked_add(c)) {
                    (Some(row), Some(col)) => self.get_display(row, col),
                    _ => String::new(),
                });
            }
        }
        out
    }

    /// Column header text for a zero-based column (`0 -> "A"`).
    pub fn col_name(col: u32) -> String {
        CellAddr::col_name(col)
    }

    pub fn cell_count(&self) -> u32 {
        self.sheet.len() as u32
    }
}

fn csv_quote(f: &str) -> String {
    if f.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", f.replace('"', "\"\""))
    } else {
        f.to_string()
    }
}

/// Minimal RFC 4180 parser: quoted fields, doubled quotes, CRLF or LF, trailing newline optional.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut any = false; // the current record has content
    let mut chars = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .chars()
        .peekable();
    while let Some(ch) = chars.next() {
        any = true;
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' | '\n' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                any = false;
            }
            _ => field.push(ch),
        }
    }
    if any {
        row.push(field);
        rows.push(row);
    }
    rows
}
