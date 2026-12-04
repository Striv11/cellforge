//! Sheet model: cell storage, dependency graph and topological recalculation.
//!
//! Editing a cell recomputes only its transitive dependents, in dependency
//! order. Cells that sit on (or downstream of) a cycle evaluate to `#CYCLE!`.
use crate::addr::{CellAddr, Range};
use crate::eval::{eval, Context};
use crate::parser::{parse, ParseError};
use crate::value::{ErrorKind, Value};
use crate::Expr;
use std::collections::VecDeque;
use std::hash::{BuildHasherDefault, Hasher};

/// Small multiply-rotate hasher (FxHash-style). Keys are our own cell
/// addresses, so DoS-resistant SipHash is unnecessary and ~3x slower.
#[derive(Default, Clone)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type FastBuild = BuildHasherDefault<FastHasher>;
type HashMap<K, V> = std::collections::HashMap<K, V, FastBuild>;
type HashSet<K> = std::collections::HashSet<K, FastBuild>;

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

/// Rows per bucket in the range index.
const CHUNK: u32 = 1024;
/// Ranges touching more buckets than this go to a linearly scanned list.
const MAX_BUCKETS: u64 = 4096;

/// Spatial index of (range -> formula cell). Ranges are registered in every
/// `(col, row / CHUNK)` bucket they overlap, so finding the ranges that
/// contain a cell touches one bucket instead of every range in the sheet.
#[derive(Clone, Debug, Default)]
struct RangeIndex {
    buckets: HashMap<(u32, u32), Vec<(Range, CellAddr)>>,
    wide: Vec<(Range, CellAddr)>,
}

impl RangeIndex {
    fn bucket_keys(r: &Range) -> Option<impl Iterator<Item = (u32, u32)>> {
        let (c0, c1) = (r.start.col, r.end.col);
        let (k0, k1) = (r.start.row / CHUNK, r.end.row / CHUNK);
        let n = u64::from(c1 - c0 + 1) * u64::from(k1 - k0 + 1);
        (n <= MAX_BUCKETS).then(|| (c0..=c1).flat_map(move |c| (k0..=k1).map(move |k| (c, k))))
    }

    fn insert(&mut self, r: Range, f: CellAddr) {
        match Self::bucket_keys(&r) {
            Some(keys) => {
                for k in keys {
                    self.buckets.entry(k).or_default().push((r, f));
                }
            }
            None => self.wide.push((r, f)),
        }
    }

    fn remove(&mut self, r: &Range, f: CellAddr) {
        match Self::bucket_keys(r) {
            Some(keys) => {
                for k in keys {
                    if let Some(v) = self.buckets.get_mut(&k) {
                        v.retain(|(rr, ff)| !(*ff == f && rr == r));
                        if v.is_empty() {
                            self.buckets.remove(&k);
                        }
                    }
                }
            }
            None => self.wide.retain(|(rr, ff)| !(*ff == f && rr == r)),
        }
    }

    fn containing(&self, a: CellAddr) -> impl Iterator<Item = CellAddr> + '_ {
        self.buckets
            .get(&(a.col, a.row / CHUNK))
            .into_iter()
            .flatten()
            .chain(self.wide.iter())
            .filter(move |(r, _)| in_range(r, a))
            .map(|(_, f)| *f)
    }
}

/// Cells to recompute (index = id) and `(from, to)` edges among them.
struct Graph {
    nodes: Vec<CellAddr>,
    edges: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    cells: HashMap<CellAddr, Cell>,
    /// precedent cell -> formula cells that read it directly.
    cell_dependents: HashMap<CellAddr, HashSet<CellAddr>>,
    /// Indexed (range, formula cell that reads it) pairs.
    range_dependents: RangeIndex,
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

    /// All non-empty cells with their raw input, sorted by (row, column).
    pub fn inputs(&self) -> Vec<(CellAddr, &str)> {
        let mut v: Vec<_> = self
            .cells
            .iter()
            .map(|(a, c)| (*a, c.input.as_str()))
            .collect();
        v.sort_by_key(|(a, _)| (a.row, a.col));
        v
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
        let graph = self.dirty_closure(addr);
        Ok(self.recalc(graph))
    }

    /// Recomputes every cell from scratch; the reference the incremental path must match.
    pub fn recalc_all(&mut self) -> Vec<CellAddr> {
        let nodes: Vec<CellAddr> = self.cells.keys().copied().collect();
        let ids: HashMap<CellAddr, u32> = nodes.iter().zip(0u32..).map(|(a, i)| (*a, i)).collect();
        let mut edges = Vec::new();
        for (i, &a) in (0u32..).zip(&nodes) {
            edges.extend(
                self.direct_dependents(a)
                    .filter_map(|f| ids.get(&f).map(|&j| (i, j))),
            );
        }
        self.recalc(Graph { nodes, edges })
    }

    fn register(&mut self, addr: CellAddr, content: &Content) {
        if let Content::Formula { cells, ranges, .. } = content {
            for c in cells {
                self.cell_dependents.entry(*c).or_default().insert(addr);
            }
            for r in ranges {
                self.range_dependents.insert(*r, addr);
            }
        }
    }

    fn unregister(&mut self, addr: CellAddr) {
        if let Some(Cell {
            content: Content::Formula { cells, ranges, .. },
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
            for r in ranges {
                self.range_dependents.remove(r, addr);
            }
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
        by_cell.chain(self.range_dependents.containing(addr))
    }

    /// Dirty set (`start` plus everything transitively downstream) with the
    /// dependency edges among those cells, found in a single walk.
    fn dirty_closure(&self, start: CellAddr) -> Graph {
        let mut ids: HashMap<CellAddr, u32> = HashMap::default();
        ids.insert(start, 0);
        let mut nodes = vec![start];
        let mut edges = Vec::new();
        let mut next = 0;
        while next < nodes.len() {
            let a = nodes[next];
            for d in self.direct_dependents(a) {
                let j = *ids.entry(d).or_insert_with(|| {
                    nodes.push(d);
                    (nodes.len() - 1) as u32
                });
                edges.push((next as u32, j));
            }
            next += 1;
        }
        Graph { nodes, edges }
    }

    /// Evaluates the graph's cells in topological order (Kahn). Anything that
    /// never reaches in-degree zero is on or downstream of a cycle -> `#CYCLE!`.
    fn recalc(&mut self, g: Graph) -> Vec<CellAddr> {
        let Graph { nodes, edges } = g;
        let n = nodes.len();
        // CSR adjacency.
        let mut start = vec![0u32; n + 1];
        let mut indeg = vec![0u32; n];
        for &(f, t) in &edges {
            start[f as usize + 1] += 1;
            indeg[t as usize] += 1;
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut adj = vec![0u32; edges.len()];
        for &(f, t) in &edges {
            adj[fill[f as usize] as usize] = t;
            fill[f as usize] += 1;
        }
        let mut ready: Vec<u32> = (0..n as u32).filter(|&i| indeg[i as usize] == 0).collect();
        ready.sort_by_key(|&i| nodes[i as usize]);
        let mut queue: VecDeque<u32> = ready.into();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = queue.pop_front() {
            let a = nodes[i as usize];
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
            for &f in &adj[start[i as usize] as usize..start[i as usize + 1] as usize] {
                indeg[f as usize] -= 1;
                if indeg[f as usize] == 0 {
                    queue.push_back(f);
                }
            }
        }
        if order.len() < n {
            let mut stuck: Vec<CellAddr> =
                (0..n).filter(|&i| indeg[i] > 0).map(|i| nodes[i]).collect();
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
