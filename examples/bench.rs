//! Run: cargo run --release --example bench
use cellforge::{CellAddr, Sheet};
use std::time::Instant;

fn main() {
    let n = 100_000u32;
    let a = |col: u32, row: u32| CellAddr::new(row, col);

    let mut s = Sheet::new();
    s.set(a(0, 0), "1").unwrap();
    for r in 1..n {
        s.set(a(0, r), &format!("=A{}+1", r)).unwrap();
    }
    let t = Instant::now();
    let done = s.set(a(0, 0), "2").unwrap();
    println!("chain edit: {} cells in {:?}", done.len(), t.elapsed());

    let mut s = Sheet::new();
    for r in 0..n {
        s.set(a(0, r), "1").unwrap();
    }
    s.set(a(1, 0), &format!("=SUM(A1:A{n})")).unwrap();
    let t = Instant::now();
    let done = s.set(a(0, 50_000), "2").unwrap();
    println!("sum edit: {} cells in {:?}", done.len(), t.elapsed());
}
