# Work log

Newest entries at the bottom. Each entry records what actually changed, what was learned, and what comes next.

## 2026-11-30 (day 1)
- Picked a spreadsheet engine in Rust (→ WASM later): new language and domain versus the recent mostly-TypeScript cognition/consumer projects, and it comes from the ★ commercial section.
- Built the formula front end: A1 addresses and ranges, values and error kinds, lexer, precedence-climbing parser with Excel quirks (`-2^2 = 4`, left-associative `^`), a nesting limit, and a pure evaluator with 12 functions. 18 tests; `bash check.sh` is green.
- Added CI, a placeholder landing page and the Pages workflow so the live link works from day one.
- Learned: ranges as direct function args skip text, but direct text args that are not numeric give `#VALUE!`. That distinction matters for SUM.
- Next (day 2): sheet model, reverse dependency graph, topological recalculation and `#CYCLE!` detection.
