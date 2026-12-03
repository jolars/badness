# Performance

<a id="benchmarks"></a>

These benchmarks compare the speed of Badness's formatter, linter, and language
server with other LaTeX tools. They also compare the language servers' memory
use. The tools differ in formatting style, lint coverage, and editor features,
so the timings alone cannot tell you which tool best suits your work.

## Formatter

We compare `badness` with [`tex-fmt`](https://github.com/wgunderwood/tex-fmt)
and [`latexindent`](https://github.com/cmhughes/latexindent.pl) on individual
documents. Files that `badness` cannot format are excluded from every tool's
results.

{{ benchmark-meta }}

### Single-file results

{{ benchmark-results }}

### Whole-project results

This comparison measures the time to check formatting across the `.tex` files of
[`kks32/phd-thesis-template`]. Both tools compute the formatted output without
writing changes to disk. `latexindent` is omitted because it has no recursive
directory mode.

{{ benchmark-project-results }}

## Linter

We compare `badness lint` with [`lacheck`](https://ctan.org/pkg/lacheck) and
[`chktex`](https://ctan.org/pkg/chktex) on the same individual documents. Each
linter checks for a different set of problems. Neither comparison tool has a
recursive directory mode, so this benchmark covers individual files only.

{{ lint-benchmark-meta }}

{{ lint-benchmark-results }}

## Language server

We compare Badness with [TexLab](https://github.com/latex-lsp/texlab) by opening
the same five documents in the complete thesis project. The benchmark measures
how long each server takes to start, respond to editor requests, and finish
background work, as well as how much memory it uses.

{{ memory-benchmark-meta }}

### Speed

The startup measurements cover three stages:

- **Initialize** measures the server's response to the editor's initialization
  request.
- **Workspace ready** measures the time from process start until background
  indexing settles.
- **Open files ready** measures the time from opening the documents until
  diagnostics arrive and background work settles.

The latency chart covers requests in an already open workspace and the time from
editing a citation to finding its new definition. Each operation appears for the
servers that support it. Tooltips and expandable tables show the median, 95th
percentile (p95), and how much information each server returned.

{{ lsp-benchmark-results }}

### Memory

The chart shows median memory use across three fresh sessions, including child
processes. **RSS** counts resident memory, including shared pages in each
process. The tooltips also show **PSS**, which divides shared pages among the
processes using them to estimate their share of physical memory.

{{ memory-benchmark-results }}

## Reproducibility

<a id="documents"></a> <a id="formatter-and-linter-commands"></a>
<a id="language-server-sessions"></a>

[Reproduce these benchmarks in the
repository](https://github.com/jolars/badness/blob/main/benches/README.md#reproducibility).

[`kks32/phd-thesis-template`]: https://github.com/kks32/phd-thesis-template
