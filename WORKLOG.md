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
