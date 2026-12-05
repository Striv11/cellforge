# cellforge

> A spreadsheet engine written from scratch in Rust: formula parser, dependency graph and incremental recalculation, compiled to WebAssembly with a 100k-row grid.

![CI](https://github.com/Striv11/cellforge/actions/workflows/ci.yml/badge.svg)

**Live demo:** https://striv11.github.io/cellforge/ (landing page now; interactive app planned for day 4-5)

## Problem
Spreadsheets are the world's most-used programming environment, yet the engine underneath is rarely understood: how does editing one cell recompute only what changed, how are cycles detected, and how does a grid stay smooth at 100,000 rows? cellforge is for people who want a small, readable, tested engine they can embed or learn from, and a fast in-browser sheet built on it.

## Motivation
Building it from scratch exercises several classic engineering ideas:
- a hand-written lexer and precedence-climbing parser with Excel-compatible quirks (`-2^2 = 4`, left-associative `^`), hard nesting limits and positioned errors;
- a dependency graph with range dependencies and topological, incremental recalculation with cycle detection;
- a Rust core compiled to WASM, driven by a virtualized canvas grid, with no server and no data leaving the browser.

## Architecture
```
 formula text --> lexer --> parser --> Expr (AST)
                                         |
                    +--------------------+------------------+
                    v                                       v
        references() -> dependency graph (day 2-3)     eval(Expr, Context) -> Value
                    |                                       ^
                    +---- Sheet: cells + dirty set --------+
                                         |
                       wasm-bindgen API (day 4) -> canvas grid UI (day 5)
```
Invariants: evaluation never panics (errors are `Value::Error`), parsing never recurses beyond a fixed depth, and incremental recalculation must equal a full recompute.

Module map (`src/`): `addr` (A1 addresses, ranges), `value` (values, errors), `ast`, `parser`, `eval`, `sheet` (cells, dependency graph, recalculation), `engine` (primitive-typed facade for the JS/WASM boundary: `set_cell`, `get_display`, `viewport`, plus `undo`/`redo`, `export_csv`/`import_csv` and `copy_range`), `shift` (relative-reference shifting for copy/paste).

Cycles: a cell that is on, or statically downstream of, a cycle evaluates to `#CYCLE!`, even if a lazy function like `IF` would skip the cyclic branch. This keeps incremental and full recalculation identical.

## Setup
Prerequisites: a stable Rust toolchain (rustfmt, clippy).
```
bash check.sh        # fmt check, clippy -D warnings, tests
cargo test
```

## Demo
Planned. Day 2 status: the engine is usable as a library. Formula front end:
```rust
use cellforge::{eval, parse, CellAddr, Context, Value};
struct Empty;
impl Context for Empty { fn cell(&self, _: CellAddr) -> Value { Value::Empty } }
assert_eq!(eval(&parse("ROUND(2*(3+4)^2/7, 1)").unwrap(), &Empty), Value::Number(14.0));
```
Sheet with incremental recalculation:
```rust
use cellforge::{CellAddr, Sheet};
let a = |s| CellAddr::parse(s).unwrap();
let mut sheet = Sheet::new();
sheet.set(a("A1"), "2").unwrap();
sheet.set(a("B1"), "=A1*10").unwrap();
sheet.set(a("A1"), "5").unwrap(); // recomputes only B1
assert_eq!(sheet.get(a("B1")).to_string(), "50");
```
The interactive browser demo (type formulas, scroll 100k rows) is on the roadmap.

## Performance
`cargo run --release --example bench` (100k cells, release build, one dev machine):

| Edit | Cells recomputed | Time |
|------|------------------|------|
| head of a 100k-cell `=A{n}+1` chain | 100,000 | ~33 ms (budget 50 ms) |
| one cell inside a 100k-cell `SUM` range | 2 | ~3.4 ms (budget 20 ms) |

Range dependencies are stored once per range in a `(column, row/1024)` bucket index (very large ranges use a fallback list), never expanded per cell. Recalculation walks the dirty closure once, then runs Kahn's algorithm over dense integer ids with a small Fx-style hasher.

## Design decisions & trade-offs
- Excel semantics where cheap (precedence, coercions, case-insensitive text compare) so formulas behave as users expect.
- Zero runtime dependencies in the core to keep the WASM binary small.
- Errors are values, not exceptions, so a bad cell never takes down the sheet.

## Roadmap
See [PLAN.md](PLAN.md) for the 7-day arc.
- [x] Day 1: addresses, parser, evaluator
- [x] Day 2: sheet model, dependency graph, cycles
- [x] Day 3: incremental recalculation and benchmarks
- [ ] Day 4: WASM bindings, minimal grid
- [ ] Day 5: virtualized grid UI
- [ ] Day 6 (lookup functions, undo/redo and CSV import/export done natively): more functions, undo/redo, CSV, persistence
- [ ] Day 7: charts, Playwright E2E, release

## License
MIT. See [LICENSE](LICENSE).
