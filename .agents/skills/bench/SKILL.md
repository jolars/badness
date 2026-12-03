---
name: bench
description: Use when the user wants to (re)run the formatter/linter speed benchmark, compare LSP speed or memory with texlab, or refresh the docs benchmark page — "run the benchmark", "task bench", "task bench:lsp", "LSP vs texlab", "update the benchmark numbers", "refresh benchmarks". Regenerates the requested committed JSON artifact that feeds docs/src/guide/performance.md, then fact-checks that page against the code.
---

# bench

Wall-clock speed benchmark of `badness` against comparable tools, via
`hyperfine`: the **formatter** against
[`tex-fmt`](https://github.com/wgunderwood/tex-fmt) and
[`latexindent`](https://github.com/cmhughes/latexindent.pl), and the **linter**
against [`lacheck`](https://ctan.org/pkg/lacheck) and
[`chktex`](https://ctan.org/pkg/chktex). Driven by `benches/compare_format.sh`.

It measures *speed only*, never output or diagnostic equivalence — the tools do
genuinely different amounts of work (`latexindent` only indents; `tex-fmt` breaks
overfull lines greedily but does not reflow, so it moves far less text than
`badness`; the three linters find different problem classes). The absolute
milliseconds are real latencies but are machine- and run-dependent, and a
cross-tool difference is not a claim that one tool is faster at the same job.

The benchmarks are **regenerated manually** by this skill. They are never run at
site-build time or in CI—the docs page only renders the committed JSON.

## Steps

1. **Fetch the corpus** if it is missing (the larger documents are gitignored;
   `small.tex` is committed):

   ```sh
   task bench:download
   ```

2. **Run the requested benchmark.** The CLI speed task rewrites
   `benches/benchmark_results.json`; the Linux-only LSP task runs three fresh
   Badness and TexLab language-server sessions and rewrites
   `benches/memory_results.json`:

   ```sh
   task bench
   task bench:lsp
   ```

   `task bench:memory` remains an alias for `task bench:lsp`.

   Best results need `tex-fmt`, `latexindent`, `lacheck`, `chktex`, `hyperfine`,
   and `jq` on `PATH` (without hyperfine+jq it falls back to a mean-only shell
   loop and min/max become `null`). Tools absent from `PATH` are skipped;
   documents `badness` cannot format yet (parser diagnostics) are skipped with a
   note. `lacheck` and `chktex` are shipped with TeX Live.

   The LSP task requires `texlab`, Python, and readable `/proc/smaps_rollup`.
   It fails on a protocol error, server exit, or 60-second settle timeout rather
   than committing a partial comparison.

3. **Fact-check** the [benchmark reproduction instructions](../../../benches/README.md)
   against the scripts. In the performance page, verify that the chart descriptions
   match the artifact and that the link points to the README.

4. **Verify the documentation build** with `task docs`. Check that the generated
   performance page contains the charts and data tables and that the benchmark
   markers have been replaced.

## How the page is wired

- `benches/compare_format.sh --out benches/benchmark_results.json` writes the
  artifact (schema v2: `meta`, `documents`, `results` for the formatter, and
  `lint_results` for the linter — same row shape, the `formatter` key holding the
  tool name).
- `docs/doc-utils/src/lib.rs` (`insert_benchmarks`) reads that JSON from the
  repository and generates the formatter and linter fragments for
  `docs/src/guide/performance.md` at build time.
- `benches/compare_lsp_memory.sh --out benches/memory_results.json` drives the
  external sessions through `benches/lsp_memory_compare.py`; `memory.rs` in the
  docs preprocessor renders its setup, speed, and memory result markers.
- The companion in-process micro-bench / flamegraph workflow lives in
  `benches/README.md` and is **out of scope** for this skill.
