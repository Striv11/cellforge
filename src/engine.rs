//! A string/integer-only facade over [`Sheet`], shaped for a JS/WASM boundary.
//!
//! Everything here uses primitive types (`u32`, `&str`, `String`, `Vec<String>`) so a
//! `wasm-bindgen` wrapper can be a one-line-per-method forward. Rows and columns are
//! zero-based; out-of-range coordinates never panic.
use crate::addr::{CellAddr, MAX_COLS, MAX_ROWS};
use crate::sheet::Sheet;

#[derive(Default)]
pub struct Engine {
    sheet: Sheet,
}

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
    pub fn set_cell_at(&mut self, row: u32, col: u32, input: &str) -> Result<u32, String> {
        if row >= MAX_ROWS || col >= MAX_COLS {
            return Err(format!("cell out of range: row {row}, col {col}"));
        }
        self.sheet
            .set(CellAddr::new(row, col), input)
            .map(|v| v.len() as u32)
            .map_err(|e| e.to_string())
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
