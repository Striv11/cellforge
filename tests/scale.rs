//! Scale behavior: only transitive dependents recompute, and range
//! dependencies are indexed rather than expanded per cell.
use cellforge::{CellAddr, Sheet};

fn addr(col: u32, row: u32) -> CellAddr {
    CellAddr::new(row, col)
}

#[test]
fn chain_edit_recomputes_exactly_the_tail() {
    let n = 5_000u32;
    let mut s = Sheet::new();
    s.set(addr(0, 0), "1").unwrap();
    for r in 1..n {
        s.set(addr(0, r), &format!("=A{}+1", r)).unwrap();
    }
    assert_eq!(s.get(addr(0, n - 1)).to_string(), n.to_string());
    let done = s.set(addr(0, 0), "10").unwrap();
    assert_eq!(done.len(), n as usize);
    assert_eq!(s.get(addr(0, n - 1)).to_string(), (n + 9).to_string());
    // Editing the middle only touches the tail.
    let done = s.set(addr(0, n - 10), "0").unwrap();
    assert_eq!(done.len(), 10);
}

#[test]
fn unrelated_ranges_are_not_recomputed() {
    let mut s = Sheet::new();
    for c in 0..50u32 {
        let col = CellAddr::new(0, c).to_string();
        let col = col
            .trim_end_matches(|ch: char| ch.is_ascii_digit())
            .to_string();
        s.set(addr(c, 0), "1").unwrap();
        s.set(addr(c, 2000), &format!("=SUM({col}1:{col}1000)"))
            .unwrap();
    }
    let done = s.set(addr(7, 500), "5").unwrap();
    assert_eq!(done.len(), 2, "only the edited cell and its own SUM");
    assert_eq!(s.get(addr(7, 2000)).to_string(), "6");
}

#[test]
fn ranges_spanning_many_buckets_and_wide_ranges_work() {
    let mut s = Sheet::new();
    s.set(addr(0, 0), "=SUM(B1:B100000)").unwrap();
    s.set(addr(1, 99_999), "3").unwrap();
    s.set(addr(1, 2_000), "4").unwrap();
    assert_eq!(s.get(addr(0, 0)).to_string(), "7");
    // A whole-grid range falls back to the wide list.
    s.set(addr(30, 5), "=COUNT(A1:Z200000)").unwrap();
    s.set(addr(25, 199_999), "1").unwrap();
    assert_eq!(s.get(addr(30, 5)).to_string(), "4");
    // Replacing the formula removes it from every bucket.
    s.set(addr(0, 0), "0").unwrap();
    let done = s.set(addr(1, 2_000), "9").unwrap();
    assert!(!done.contains(&addr(0, 0)));
}
