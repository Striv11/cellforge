# Work log

Newest entries at the bottom. Each entry records what actually changed, what was learned, and what comes next.

## 2026-11-30 (day 1)
- Picked a spreadsheet engine in Rust (→ WASM later): new language and domain versus the recent mostly-TypeScript cognition/consumer projects, and it comes from the ★ commercial section.
- Built the formula front end: A1 addresses and ranges, values and error kinds, lexer, precedence-climbing parser with Excel quirks (`-2^2 = 4`, left-associative `^`), a nesting limit, and a pure evaluator with 12 functions. 18 tests; `bash check.sh` is green.
- Added CI, a placeholder landing page and the Pages workflow so the live link works from day one.
- Learned: ranges as direct function args skip text, but direct text args that are not numeric give `#VALUE!`. That distinction matters for SUM.
- Next (day 2): sheet model, reverse dependency graph, topological recalculation and `#CYCLE!` detection.

## 2026-11-30 (day 2)
- Added `Sheet`: constants/text/formulas, a reverse dependency graph (cell deps plus range deps), Kahn topological recalculation limited to the transitive dependents of an edit, and `#CYCLE!` for self, mutual and range cycles. `set` returns the recomputed cells (day 3 will assert on this); parse errors leave the sheet untouched.
- Property test (40 seeds x 120 random edits) compares incremental state to `recalc_all` after every edit.
- Learned: the property test immediately found that lazy `IF` could skip a cyclic branch incrementally while a full recompute flagged it. Fixed by tracking a `cyclic` set and treating any static read of a cyclic cell as cyclic.
- Next (day 3): range deps are currently a linear list scanned per lookup; replace with an indexed structure, add the 100k chain / SUM benchmarks and document them.

## 2026-12-01 (day 3)
- Replaced the linear range-dependency list with a bucket index keyed by (column, row/1024); ranges that would span >4096 buckets fall back to a scanned list. Rewrote recalculation to find the dirty closure in one walk and run Kahn over dense ids/CSR with a cheap Fx-style hasher.
- Added `tests/scale.rs` (exact recompute counts, unrelated ranges untouched, multi-bucket and wide ranges, formula replacement unregisters) and `examples/bench.rs`. Chain edit of 100k cells: 109 ms -> 33 ms; 100k SUM range edit ~3 ms. The day-2 incremental==full property test still passes.
- Learned: most of the time was SipHash and per-node hash-map/Vec allocation, not the algorithm; dense ids gave the last big win. Two of my own tests initially put a formula inside its own range and correctly got `#CYCLE!`.
- Next (day 4): wasm-bindgen bindings (`set_cell`, `get_display`, `viewport`), Node smoke test, minimal canvas grid.

## 2026-12-02 (day 4, part 1)
- Added `Engine`, a facade over `Sheet` using only primitives (`set_cell` by A1 or row/col, `get_display`, `get_input`, `viewport` row-major window, `col_name`). Out-of-range coordinates return errors or empty strings, never panic; a parse error leaves the sheet unchanged. `tests/engine.rs` covers recompute counts, errors, cycles in a viewport, grid edges and a row-100000 cell.
- Blocker: this environment has no `wasm32-unknown-unknown` target, `wasm-bindgen` or network, so the actual wasm build and Node smoke test could not be done or verified. I did not fake them; Day 4 stays unticked in PLAN.md.
- Next: with the target available, add a `wasm` feature with a thin `#[wasm_bindgen]` wrapper around `Engine`, the Node smoke test, and the canvas grid in `web/`.

## 2026-12-03 (day 4 still blocked; Day 6 work pulled forward)
- Environment still has no `wasm32-unknown-unknown` target, wasm-bindgen or network, so the wasm wrapper, Node smoke test and grid remain undone and Day 4 stays unticked.
- Instead of idling, added native engine work that does not depend on wasm: `#N/A` error kind plus IFERROR, COUNTIF/SUMIF (operator criteria, same-type matching, offset-aligned sum range), INDEX, MATCH (exact / ascending / descending) and VLOOKUP (exact and approximate). Unit tests in `eval.rs` and a recalculation test in `tests/engine.rs` (editing a lookup table updates dependents).
- Learned: these functions only take ranges for their table arguments, so the existing static range-dependency tracking covers them with no graph changes.
- Next: with a wasm toolchain, do the wasm-bindgen wrapper + Node smoke test + grid (Day 4); otherwise TEXT-lite, CSV import/export and undo/redo.

## 2026-12-04 (day 4 still blocked; Day 6 work continued)
- Still no wasm target/wasm-bindgen/network, so Day 4 stays unticked.
- Added undo/redo to `Engine` (per-edit before/after inputs, 1000-step cap, new edit clears redo, failed parses are not recorded) and RFC 4180 CSV export/import. Export writes raw inputs so formulas round-trip; import is one undo step and atomic (any bad field rolls everything back).
- Tests in `tests/engine.rs`: undo/redo with recalculation, redo invalidation, CSV quoting round trip, atomic import and undo of an import. Two of my first assertions were wrong (my arithmetic, not the engine); fixed the expectations after checking by hand.
- Next: TEXT-lite, copy/paste with relative-reference shifting; wasm wrapper + Node smoke test + grid once a toolchain exists.

## 2026-12-05 (day 4 still blocked; Day 6 work continued)
- Still no wasm target/wasm-bindgen/network, so Day 4 stays unticked.
- Added copy/paste with relative-reference shifting: `shift::shift_formula` rewrites formula text (keeps `$` absolutes, skips string literals, numeric literals like `1E5` and function names like `LOG10(`), and `Engine::copy_range` copies or cuts a block as one atomic, undoable step. Overlapping source/destination reads original inputs first; a reference that would leave the grid fails the whole paste with nothing changed.
- Tests: unit tests for shifting and two engine tests (recalculation of pasted formulas, undo, atomic failure, cut, overlap). My first test versions had wrong expectations about undo step counts; fixed the tests, not the engine.
- Next: TEXT-lite and autosave serialization; wasm wrapper + Node smoke test + grid once a toolchain exists.
