# badness-formatter

The formatting engine behind [badness](https://badness.dev/), a formatter,
linter, and language server for LaTeX — extracted so that other tools (for
example a dprint Wasm plugin) can embed it.

Formatting is deterministic and rule-based on the lossless CST from
[`badness-parser`](https://crates.io/crates/badness-parser), through a
Wadler/Prettier-style layout engine. The formatter changes only *trivia*
(whitespace, newlines, comments, `.dtx` margins) — it never inserts, deletes, or
rewrites a non-trivia token — and it is idempotent: `fmt(fmt(x)) == fmt(x)`.
Protected regions (`verbatim`, `lstlisting`, `\verb`, comments) are never
altered. Both LaTeX (`.tex`, `.sty`/`.cls`, `.dtx`, `.ins`) and BibTeX (`.bib`,
via the `bib` module) are covered.

The crate builds for `wasm32-unknown-unknown`; the filesystem-facing batch APIs
live in the `badness` CLI crate instead.

Use `format` for LaTeX with default settings or `format_with_options` to
configure the layout, lexer, and project context together.

```rust
use badness_formatter::{FormatStyle, LatexFormatOptions, format_with_options};
use badness_formatter::parser::{LatexFlavor, LexConfig};

let style = FormatStyle::default().with_line_width(100);
let mut options = LatexFormatOptions::new(style);
options.lex_config = LexConfig::from(LatexFlavor::Package);
let formatted = format_with_options(r"\newcommand{\my@macro}{value}", options)
    .expect("format succeeds");
```

Use `formatter::format_node_with_options` to format a tree from
`badness-parser`. The two crates share Rowan types. For a selection, use
`formatter::format_node_selection_with_options` and apply its returned text to
its returned byte range.

For BibTeX, use `bib::format` or pass a `FormatStyle` to
`bib::format_with_style`.

Two optional features, both off by default, exist for embedders that expose the
style as configuration: `serde` makes `FormatStyle` and its enums
(de)serializable under `badness.toml`'s kebab-case spellings (`single-line`),
and `schema` additionally derives `schemars::JsonSchema`, so an embedder can
publish a config schema that enumerates the real accepted values instead of
restating them.

See the [architecture
documentation](https://badness.dev/development/architecture.html#the-formatter)
for the engine's design.
