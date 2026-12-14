# badness-parser

The parser behind [badness](https://badness.dev/), a formatter, linter, and
language server for LaTeX — extracted so that other tools can embed it.

It is a generic, error-tolerant, hand-written recursive-descent parser in the
rust-analyzer mold: it treats input as TeX surface syntax and always produces a
**lossless** [rowan](https://crates.io/crates/rowan) concrete syntax tree
(`reconstruct(text) == text`, byte for byte), with errors carried alongside the
tree instead of aborting it. It covers LaTeX (`.tex`, `.sty`/`.cls`, `.dtx`,
`.ins`) and, in the `bib` module, BibTeX/BibLaTeX (`.bib`) as a parallel
pipeline on the same architecture.

Semantics live in the `semantic` module as a separate layer over the CST: a
command-signature database (arity, verbatim-ness, sectioning — including a
generated signature tier for thousands of package commands), definition
scanning, expl3 support, labels, and document outlines. Meaning reaches the
grammar only through a small set of curated routing facts; everything else stays
in this layer.

The crate builds for `wasm32-unknown-unknown`.

## Embedding API

Use `parser::parse`, `parser::parse_with_flavor`, or
`parser::parse_with_declarations` for LaTeX, and `bib::parse` for BibTeX.
`LexConfig::default().with_dtx(true)` enables docstrip mode. For ordinary
package or class sources, pass `LatexFlavor::Package` to start with `@` as a
letter.

Both parsers return a lossless tree through `syntax()`, even when `errors()`
contains diagnostics. Each diagnostic has a human-readable `message()` and a
half-open `range()` in UTF-8 bytes. Diagnostic wording, recovery, token
boundaries, node nesting, and raw kind numbers may evolve. Match both
`SyntaxKind` enums with a fallback arm and use the typed wrappers in `ast` and
`bib::ast` for common syntax queries. The single-file semantic entry points are
`semantic::SemanticModel::build` and `bib::semantic::Model::build`.

Import Rowan types through `badness_parser::rowan` to share the same type
identity as the parser and formatter. A semver-incompatible Rowan upgrade
requires a breaking release of the engine crates. The `unstable` Cargo feature
exposes lower-level interfaces for workspace clients, including incremental
reparse and access to the generated signature catalog. Those interfaces may
change in any release.

See the [architecture
documentation](https://badness.dev/development/architecture.html#the-parser) for
the design.
