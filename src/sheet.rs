//! Sheet model: cell storage, dependency graph and topological recalculation.
//!
//! Editing a cell recomputes only its transitive dependents, in dependency
//! order. Cells that sit on (or downstream of) a cycle evaluate to `#CYCLE!`.
use crate::addr::{CellAddr, Range};
use crate::eval::{eval, Context};
use crate::parser::{parse, ParseError};
use crate::value::{ErrorKind, Value};
use crate::Expr;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Debug)]
enum Content {
    Constant(Value),
    Formula {
        expr: Expr,
        cells: Vec<CellAddr>,
        ranges: Vec<Range>,
    },
}

#[derive(Clone, Debug)]
struct Cell {
    input: String,
    content: Content,
    value: Value,
}

/// Strips absolute-reference flags so `$A$1` and `A1` share one key.
fn key(a: CellAddr) -> CellAddr {
    CellAddr::new(a.row, a.col)
}

fn in_range(r: &Range, a: CellAddr) -> bool {
    (r.start.row..=r.end.row).contains(&a.row) && (r.start.col..=r.end.col).contains(&a.col)
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    cells: HashMap<CellAddr, Cell>,
    /// precedent cell -> formula cells that read it directly.
    cell_dependents: HashMap<CellAddr, HashSet<CellAddr>>,
    /// (range, formula cell that reads it).
    range_dependents: Vec<(Range, CellAddr)>,
    /// Cells currently on or downstream of a cycle. Tracked explicitly (not by
    /// value) so lazy functions like IF cannot hide a static dependency on a cycle.
    cyclic: HashSet<CellAddr>,
}

impl Context for Sheet {
    fn cell(&self, addr: CellAddr) -> Value {
        self.get(addr)
    }
}

impl Sheet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Current value of a cell (`Empty` when unset).
    pub fn get(&self, addr: CellAddr) -> Value {
        self.cells
            .get(&key(addr))
            .map_or(Value::Empty, |c| c.value.clone())
    }

    /// The raw text the user entered, if any.
    pub fn input(&self, addr: CellAddr) -> Option<&str> {
        self.cells.get(&key(addr)).map(|c| c.input.as_str())
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Sets a cell from user input: `=formula`, a number, `TRUE`/`FALSE`, text,
    /// or an empty string to clear. On a parse error the sheet is unchanged.
    ///
    /// Returns the cells that were recomputed, in evaluation order.
    pub fn set(&mut self, addr: CellAddr, input: &str) -> Result<Vec<CellAddr>, ParseError> {
        let addr = key(addr);
        let content = match input.strip_prefix('=') {
            Some(src) => {
                let expr = parse(src)?;
                let (cells, ranges) = expr.references();
                Some(Content::Formula {
                    expr,
                    cells: cells.into_iter().map(key).collect(),
                    ranges,
                })
            }
            None => constant(input).map(Content::Constant),
        };
        self.unregister(addr);
        match content {
            None => {
                self.cells.remove(&addr);
                self.cyclic.remove(&addr);
            }
            Some(content) => {
                self.register(addr, &content);
                self.cells.insert(
                    addr,
                    Cell {
                        input: input.to_string(),
                        content,
                        value: Value::Empty,
                    },
                );
            }
        }
        let mut dirty = self.transitive_dependents(addr);
        dirty.insert(addr);
        Ok(self.recalc(dirty))
    }

    /// Recomputes every cell from scratch; the reference the incremental path must match.
    pub fn recalc_all(&mut self) -> Vec<CellAddr> {
        let all = self.cells.keys().copied().collect();
        self.recalc(all)
    }

    fn register(&mut self, addr: CellAddr, content: &Content) {
        if let Content::Formula { cells, ranges, .. } = content {
            for c in cells {
                self.cell_dependents.entry(*c).or_default().insert(addr);
            }
            for r in ranges {
                self.range_dependents.push((*r, addr));
            }
        }
    }

    fn unregister(&mut self, addr: CellAddr) {
        if let Some(Cell {
            content: Content::Formula { cells, .. },
            ..
        }) = self.cells.get(&addr)
        {
            for c in cells {
                if let Some(set) = self.cell_dependents.get_mut(c) {
                    set.remove(&addr);
                    if set.is_empty() {
                        self.cell_dependents.remove(c);
                    }
                }
            }
            self.range_dependents.retain(|(_, f)| *f != addr);
        }
    }

    /// Formula cells that read `addr` directly (via a reference or a range).
    fn direct_dependents(&self, addr: CellAddr) -> impl Iterator<Item = CellAddr> + '_ {
        let by_cell = self
            .cell_dependents
            .get(&addr)
            .into_iter()
            .flatten()
            .copied();
        let by_range = self
            .range_dependents
            .iter()
            .filter(move |(r, _)| in_range(r, addr))
            .map(|(_, f)| *f);
        by_cell.chain(by_range)
    }

    fn transitive_dependents(&self, start: CellAddr) -> HashSet<CellAddr> {
        let mut seen = HashSet::new();
        let mut queue = VecDeque::from([start]);
        while let Some(a) = queue.pop_front() {
            for d in self.direct_dependents(a) {
                if seen.insert(d) {
                    queue.push_back(d);
                }
            }
        }
        seen
    }

    /// Evaluates `dirty` in topological order (Kahn). Anything that never
    /// reaches in-degree zero is on or downstream of a cycle -> `#CYCLE!`.
    fn recalc(&mut self, dirty: HashSet<CellAddr>) -> Vec<CellAddr> {
        let mut edges: HashMap<CellAddr, Vec<CellAddr>> = HashMap::new();
        let mut indeg: HashMap<CellAddr, usize> = dirty.iter().map(|a| (*a, 0)).collect();
        for &d in &dirty {
            for f in self.direct_dependents(d) {
                if let Some(n) = indeg.get_mut(&f) {
                    *n += 1;
                    edges.entry(d).or_default().push(f);
                }
            }
        }
        let mut ready: Vec<CellAddr> = indeg
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(a, _)| *a)
            .collect();
        ready.sort();
        let mut queue: VecDeque<CellAddr> = ready.into();
        let mut order = Vec::with_capacity(dirty.len());
        while let Some(a) = queue.pop_front() {
            order.push(a);
            self.cyclic.remove(&a);
            let v = if self.reads_cyclic(a) {
                self.cyclic.insert(a);
                Value::Error(ErrorKind::Cycle)
            } else {
                self.compute(a)
            };
            if let Some(c) = self.cells.get_mut(&a) {
                c.value = v;
            }
            for &f in edges.get(&a).map(|v| v.as_slice()).unwrap_or(&[]) {
                let n = indeg.get_mut(&f).expect("dirty cell");
                *n -= 1;
                if *n == 0 {
                    queue.push_back(f);
                }
            }
        }
        if order.len() < dirty.len() {
            let done: HashSet<_> = order.iter().copied().collect();
            let mut stuck: Vec<_> = dirty.difference(&done).copied().collect();
            stuck.sort();
            for a in stuck {
                self.cyclic.insert(a);
                if let Some(c) = self.cells.get_mut(&a) {
                    c.value = Value::Error(ErrorKind::Cycle);
                }
                order.push(a);
            }
        }
        order
    }

    /// True when a formula statically reads a cell that is in the cyclic set.
    fn reads_cyclic(&self, addr: CellAddr) -> bool {
        if self.cyclic.is_empty() {
            return false;
        }
        match self.cells.get(&addr).map(|c| &c.content) {
            Some(Content::Formula { cells, ranges, .. }) => {
                cells.iter().any(|c| self.cyclic.contains(c))
                    || ranges
                        .iter()
                        .any(|r| self.cyclic.iter().any(|c| in_range(r, *c)))
            }
            _ => false,
        }
    }

    fn compute(&self, addr: CellAddr) -> Value {
        match self.cells.get(&addr).map(|c| &c.content) {
            Some(Content::Constant(v)) => v.clone(),
            Some(Content::Formula { expr, .. }) => eval(expr, self),
            None => Value::Empty,
        }
    }
}

/// Interprets non-formula input. `None` means "clear the cell".
fn constant(input: &str) -> Option<Value> {
    let t = input.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(n) = t.parse::<f64>() {
        if n.is_finite() {
            return Some(Value::Number(n));
        }
    }
    if t.eq_ignore_ascii_case("true") {
        return Some(Value::Bool(true));
    }
    if t.eq_ignore_ascii_case("false") {
        return Some(Value::Bool(false));
    }
    Some(Value::Text(input.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> CellAddr {
        CellAddr::parse(s).unwrap()
    }
    fn n(x: f64) -> Value {
        Value::Number(x)
    }
    fn cyc() -> Value {
        Value::Error(ErrorKind::Cycle)
    }

    #[test]
    fn stores_constants() {
        let mut s = Sheet::new();
        s.set(a("A1"), "42").unwrap();
        s.set(a("A2"), "hello").unwrap();
        s.set(a("A3"), "true").unwrap();
        assert_eq!(s.get(a("A1")), n(42.0));
        assert_eq!(s.get(a("A2")), Value::Text("hello".into()));
        assert_eq!(s.get(a("A3")), Value::Bool(true));
        assert_eq!(s.get(a("Z9")), Value::Empty);
        assert_eq!(s.input(a("A1")), Some("42"));
    }

    #[test]
    fn formulas_follow_edits() {
        let mut s = Sheet::new();
        s.set(a("A1"), "1").unwrap();
        s.set(a("B1"), "=A1*2").unwrap();
        s.set(a("C1"), "=B1+A1").unwrap();
        assert_eq!(s.get(a("C1")), n(3.0));
        s.set(a("A1"), "10").unwrap();
        assert_eq!(s.get(a("C1")), n(30.0));
        // Absolute flags address the same cell.
        s.set(a("D1"), "=$A$1").unwrap();
        assert_eq!(s.get(a("D1")), n(10.0));
    }

    #[test]
    fn range_dependencies() {
        let mut s = Sheet::new();
        s.set(a("B1"), "=SUM(A1:A3)").unwrap();
        assert_eq!(s.get(a("B1")), n(0.0));
        s.set(a("A2"), "5").unwrap();
        assert_eq!(s.get(a("B1")), n(5.0));
        s.set(a("A3"), "7").unwrap();
        assert_eq!(s.get(a("B1")), n(12.0));
        s.set(a("A2"), "").unwrap();
        assert_eq!(s.get(a("B1")), n(7.0));
    }

    #[test]
    fn only_dependents_recompute() {
        let mut s = Sheet::new();
        s.set(a("A1"), "1").unwrap();
        s.set(a("B1"), "=A1+1").unwrap();
        s.set(a("C1"), "=B1+1").unwrap();
        s.set(a("D1"), "=99").unwrap();
        let done = s.set(a("A1"), "2").unwrap();
        assert_eq!(done, vec![a("A1"), a("B1"), a("C1")]);
    }

    #[test]
    fn cycles_are_detected() {
        let mut s = Sheet::new();
        s.set(a("A1"), "=B1").unwrap();
        s.set(a("B1"), "=A1").unwrap();
        assert_eq!(s.get(a("A1")), cyc());
        assert_eq!(s.get(a("B1")), cyc());
        s.set(a("C1"), "=A1+1").unwrap();
        assert_eq!(s.get(a("C1")), cyc());
        s.set(a("D1"), "=D1").unwrap();
        assert_eq!(s.get(a("D1")), cyc());
        s.set(a("E1"), "=SUM(E1:E3)").unwrap();
        assert_eq!(s.get(a("E1")), cyc());
    }

    #[test]
    fn breaking_a_cycle_recovers() {
        let mut s = Sheet::new();
        s.set(a("A1"), "=B1").unwrap();
        s.set(a("B1"), "=A1").unwrap();
        s.set(a("B1"), "3").unwrap();
        assert_eq!(s.get(a("A1")), n(3.0));
        assert_eq!(s.get(a("B1")), n(3.0));
    }

    #[test]
    fn parse_error_leaves_sheet_unchanged() {
        let mut s = Sheet::new();
        s.set(a("A1"), "5").unwrap();
        assert!(s.set(a("A1"), "=1+").is_err());
        assert_eq!(s.get(a("A1")), n(5.0));
        assert_eq!(s.input(a("A1")), Some("5"));
    }

    #[test]
    fn replacing_a_formula_drops_old_dependencies() {
        let mut s = Sheet::new();
        s.set(a("A1"), "1").unwrap();
        s.set(a("B1"), "=A1").unwrap();
        s.set(a("B1"), "=7").unwrap();
        let done = s.set(a("A1"), "2").unwrap();
        assert_eq!(done, vec![a("A1")]);
        assert_eq!(s.get(a("B1")), n(7.0));
    }

    /// Tiny deterministic PRNG so the property test needs no dependencies.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, m: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % m
        }
    }

    fn values(s: &Sheet) -> Vec<(CellAddr, Value)> {
        let mut v: Vec<_> = s.cells.iter().map(|(k, c)| (*k, c.value.clone())).collect();
        v.sort_by_key(|(k, _)| *k);
        v
    }

    #[test]
    fn incremental_equals_full_recompute() {
        for seed in 0..40u64 {
            let mut rng = Lcg(seed + 1);
            let mut s = Sheet::new();
            let name = |rng: &mut Lcg| {
                format!(
                    "{}{}",
                    ["A", "B", "C", "D"][rng.next(4) as usize],
                    rng.next(5) + 1
                )
            };
            for step in 0..120 {
                let target = a(&name(&mut rng));
                let input = match rng.next(7) {
                    0 => String::new(),
                    1 | 2 => format!("{}", rng.next(100)),
                    3 => format!("={}+{}", name(&mut rng), name(&mut rng)),
                    4 => format!("=SUM({}:{})", name(&mut rng), name(&mut rng)),
                    5 => format!(
                        "=IF({}>10,{},{})",
                        name(&mut rng),
                        name(&mut rng),
                        rng.next(9)
                    ),
                    _ => format!("={}*2", name(&mut rng)),
                };
                s.set(target, &input).unwrap();
                let mut full = s.clone();
                full.recalc_all();
                assert_eq!(
                    values(&s),
                    values(&full),
                    "seed {seed} step {step} set {target} = {input}"
                );
            }
        }
    }
}
