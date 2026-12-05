# Plan

Seven-day arc. Every milestone has acceptance criteria that can be checked by a test or a command.

| Day | Milestone | Acceptance criteria | Status |
|-----|-----------|---------------------|--------|
| 1 | Scaffold + formula front end | `cargo test` covers A1 address parse/print round-trip (incl. `XFD1048576`), lexer/parser with Excel precedence (`-2^2 = 4`), error positions, nesting limit (5000 parens returns `Err`, no stack overflow), pure evaluator with SUM/AVERAGE/MIN/MAX/COUNT/IF/AND/OR/NOT/ABS/ROUND/CONCAT/LEN and error propagation; `bash check.sh` green | [x] |
| 2 | Sheet model + dependency graph | `Sheet::set(addr, input)` stores numbers/text/formulas; reverse-dependency graph incl. range deps; topological recalculation; cycles yield `#CYCLE!` (A1=B1, B1=A1, self-ref) with no hang; property test: incremental result == full recompute on random edit sequences | [x] |
| 3 | Incremental recalculation at scale | Only transitive dependents of an edit are recomputed (test counts evaluations); range deps stored per-range not per-cell; benchmark: 100k-cell column chain edit < 50 ms, 100k SUM range edit < 20 ms (release build, documented in README) | [x] |
| 4 | WebAssembly bindings + minimal grid | `wasm32-unknown-unknown` build via `wasm-bindgen`; JS API `set_cell`, `get_display`, `viewport(r0,c0,rows,cols)`; headless wasm smoke test in Node passes; a canvas grid renders values and accepts typing a formula | [ ] (in progress: native `Engine` facade + tests done; wasm-bindgen wrapper, Node smoke test and grid remain) |
| 5 | Virtualized grid UI + editing UX | 100k-row grid scrolls at 60 fps (only visible cells drawn); keyboard navigation (arrows, Enter, Tab, F2, Esc), selection ranges, formula bar, click-to-insert references; light/dark design system; mobile layout | [ ] |
| 6 | More functions, formatting, persistence | VLOOKUP/INDEX/MATCH/SUMIF/COUNTIF/IFERROR (done, native) / TEXT-lite (todo); copy/paste with relative-reference shifting (done, native `Engine::copy_range`); undo/redo (done, native `Engine`); CSV import/export (done, native `Engine`); autosave to localStorage; empty state + sample sheet | [ ] |
| 7 | Charts, E2E, polish, release | Bar/line chart from a selected range; Playwright E2E for edit-recalc, cycle error, undo, CSV round trip; performance budget test in CI; screenshots + live link in README; v0.1.0 tag | [ ] |

## Stretch
- Named ranges, cross-sheet references, number formats, column resize, frozen panes.
