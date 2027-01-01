# Badness TODO

A LaTeX formatter, linter, and language server on a lossless rowan CST,
following **rust-analyzer's** architecture. See `AGENTS.md` for load-bearing
design decisions and invariants.

A cargo workspace: the `badness` root crate (CLI, linter, language server,
project/configuration) plus `badness-parser`, `badness-formatter`, and
`badness-wasm`. Parser and formatter are **intentionally interleaved**: the
formatter is the primary tool for stress-testing the parser.

Status: `[ ]` todo · `[~]` in progress · `[x]` done

## 1.0.0

### Before tagging Badness 1.0.0

- [x] **Make the root package binary-only.** The CLI, LSP, and linter ship in
  one executable. The unpublished `badness-dev` crate supports integration
  tests, benchmarks, and rule reference generation. Rust embedders use
  `badness-parser` and `badness-formatter`. Versionary's `allow-stable-major`
  applies to the CLI and its companion VS Code extension.
- [x] **Define CLI exit codes and fix JSON lint output.** Use `0` for clean runs,
  `1` for lint findings or formatting differences, and `2` for failures to
  complete the command. Keep the existing JSON array, byte offsets, and fix
  fields used by Panache. Emit `[]` for successful all-excluded runs. Report
  serialization errors, including unrepresentable filenames, as failures. Test
  exit codes, stdout, and stderr together.
- [x] **Align CLI and language-server config discovery.** Named files use the
  nearest project config, including directory scans and stdin with
  `--stdin-filepath`. Stdin without a filename starts in the working directory.
  `--config` applies one config to the entire invocation.
- [x] **Settle config validation.** Explicit declarations can shadow catalog
  entries and preserve parser-reserved spellings. Redundant key declarations
  use the built-in behavior. CLI, TOML, editor settings, and dprint agree on
  width bounds.

### Before the engine crates reach 1.0

- [x] **Make options and errors extensible.** Give `FormatStyle` and `LexConfig`
  a default-based construction path that supports new fields. Add
  `#[non_exhaustive]` to enums where new variants are likely, including
  `WrapMode`, `MathWrap`, `ItemIndent`, `SentenceLanguage`, and both
  `FormatError` enums. Preserve serde spellings and check dprint's migration
  away from struct literals. Provide a formatter options type that can grow to
  cover declarations, sentence settings, and signature scope.
- [x] **Define the supported parser API.** Support the lossless CST and shared
  Rowan types, with non-exhaustive syntax kinds and accessors for parse results
  and diagnostics. Let raw kind numbers and exact tree shapes evolve. Keep
  incremental reparse, generated signature catalog access, and compatibility
  shims behind the parser's `unstable` feature.
- [x] **Return the replacement span and text from range formatting.** Let the
  formatter expand the selection. Move the LSP and dprint to the shared entry
  point so they apply the formatter's replacement span consistently.

## Parser

## Formatter

- [ ] **Preserve significant whitespace in math and alignment**
  ([#351](https://github.com/jolars/badness/issues/351)). TeX can consume an
  operator as a macro delimiter or primitive operand before building the
  math list. Share a safety check across operator spacing, line breaking,
  and alignment. When a recognized construct has an uncertain argument
  boundary, preserve its authored spacing.

  Both examples below still change output after `72a672e`. With `amsmath`,
  pdfLaTeX prints `[1:2]` for both before formatting and `[1 :2]` and `[1 : 2]`
  afterward. Both formatted examples are idempotent.

  ```tex
  \def\point(#1+#2){\texttt{[#1:#2]}}
  \def\pair#1+#2\stop{\texttt{[#1:#2]}}
  $\point(1+% comment
  2)$
  $\pair1+2\stop$
  ```

  Further cases from the [glue report](https://github.com/jolars/badness/issues/351#issuecomment-8294051984)
  also affect text mode. Reproduced with the default settings at `72a672e`.

  - In `\begin{tabular}{ll}A\hspace{1cm}&B\end{tabular}`, inserting a
    space before `&` makes the cell trim that space and retain the explicit
    glue. The second column moves 1 cm to the right.
  - Breaking the line at `\end{minipage}\begin{minipage}` or
    `\end{tabular}B` introduces an interword space. Preserve adjacency
    when an environment can form an inline box.
  - In `\begin{tabular}{l}A\ \end{tabular}` and at the end of a file,
    trimming the space in `\ ` leaves a backslash before a newline.
    Add regression tests for the `content-change` failure reported by
    `badness debug format`.

  Add cases to `tests/typeset/` and run `task typeset:check`. Compare PDF
  word positions too, since extracted text can hide shifts in spacing.

- [ ] **Extend inline-command argument glue to `.dtx` margin prose.** The
  `inline_command_argument_glue` rule deliberately preserves pre-argument trivia
  in margin-carrying and virtual documentation streams. Enabling it there adds
  idempotency and trivia failures for `bm.dtx` and `longtable.dtx`; reduce those
  interactions and fix the structural margin boundary before widening the rule.

- [ ] **Decide whether math control-word spacing should use the lexer's ASCII
  alphabet.** The formatter's `is_control_word_letter` (`formatter/core.rs`)
  uses `char::is_alphabetic`, while the lexer uses `is_ascii_alphabetic`, so
  `\alphaβ` becomes `\alpha β`. Unlike the mode-specific `@`, `_`, and `:`
  mismatch, this is a readability judgment rather than a defect.

- [ ] **Make aligned math layout respect the configured line width.** Alignment
  padding and unbroken row bodies can exceed the width substantially; a
  two-row `align` reproducer formatted at width 40 emits a 64-column row. Add
  a width ceiling or layout-badness assertion using a long aligned display from
  `13_interval.qmd` in the RwR corpus.

- [ ] **Recognize explicit ampersand replacement in diagram grids.** A
  `tikzcd` with `ampersand replacement=\&` currently treats each row as one
  cell, so it aligns row terminators but not the individual columns (noticed
  while investigating issue #223). Recognize a replacement only when the
  environment options prove it, and retain the original separator spelling;
  `\&` elsewhere remains ordinary content.

- [ ] **Widen mandatory-keyval admission (follow-up to the `{…}` segmentation).**
  `ContentKind::Keyval` on a *mandatory* group is now consumed
  (`lower_segmented_group`; fixture `keyval_group_splits_entries`), so the setters
  `\pgfkeys`/`\tikzset`/`\lstset`/… take one entry per line instead of a prose
  reflow that wrapped mid-key. One lower-confidence admission question remains:

  - The bulk CWL tier still drops a `%keyvals` mark on a `{…}`
    (`scripts/gen_cwl_signatures.py`, `_parse_arg_shape`). The reason it gave —
    "nothing consumes the flag there" — has expired, but the other half has not: the
    mark is mechanical, and a wrong `Keyval` on a mandatory group changes typeset
    output where the same mistake on a bracket is contained. Lifting the scoping
    means first *measuring* which names would gain it (needs the pinned CWL
    source) and putting the textual ones through `task typeset:check`.

  The environment half is done: `lower_begin` now routes a matched mandatory
  keyval slot through `lower_segmented_group`, and the curated `tblr`, `longtblr`,
  and `talltblr` signatures declare their outer and inner specifications as
  keyval (`environment_keyval_group_splits_entries`). They deliberately do not
  set `align`, whose column reader expects a raw colspec group; top-level `&`
  still selects the structural grid path. The real tabularray case is covered by
  `tests/typeset/keyval_mandatory.tex`.

  This entry also sets the reach of the `blank-line-in-keyval` rule, which reads
  only the hand-curated tier: any name admitted here is a name that rule starts
  protecting.

- [ ] **Formatter-owned trailing comma (parked; the last piece of issue #47).**
  A proven-keyval `[…]` or `{…}` is a width-driven group over its top-level
  entries, and a
  `ContentKind::Keyval` argument may also break at a glued comma
  (`docs/src/development/architecture.md` § *Optional arguments, tables, and math spacing*). What is left of the old parked
  item is the Black-style trailing comma: for a proven-keyval argument, add the
  `,` when expanded and drop it when collapsed — safe as *TeX*, because
  keyval/xkeyval/pgfkeys/l3keys and `\ProcessOptions` clists all ignore empty
  entries. **Blocked on an invariant, not on data:** inserting or deleting a `,`
  is a non-trivia token edit, which the whitespace-only invariant forbids and
  `assert_format_invariants` actively catches. Landing it means amending that
  invariant and its oracle to carve out this one insertion — a decision worth
  taking on its own, not as a ride-along. The count-based *expansion* half was
  declined: width alone is already canonical, and an N-key threshold would need
  the comma count to proxy for keyval-ness, exploding comma-rich textual
  optionals. The Black/Ruff *magic trailing comma* (a trailing `,` in the
  **source** forcing one-key-per-line) stays declined too — content steering
  layout conflicts with the formatter-is-sole-authority tenet.

- [ ] Widen the prose-argument table (CWL ingest could feed it). The block half
  of the signature widening landed as `CommandSig::block`; the inline half now
  glues every matched argument slot in ordinary prose and prose-argument reflow
  in `expand_inline_prose`, independent of whether the author used spaces or
  newlines
  (`inline_command_argument_glue`). CWL ingest could still broaden the table.

- [ ] **Key-value continuation indent in an expl3 fallback statement (open scope
  call).** A key whose value continues on the next line should indent the value
  one step, which is what an author writes and what upstream overwhelmingly does
  (a sweep of latex3's `.dtx` sources: of 87 code lines ending in `=` with the
  value on the following line, **65 indent it by +2**, the rest split between 0
  and incidental alignment):

  ```tex
  ,begin-vspace:e =
    \tl_if_empty:nTF {#2}
      { \newtheoremstyle@vspace@default }
      {#2}
  ```

  Badness neither produces nor preserves this: it emits the continuation *level
  with the key*, discarding an authored `+2`. The cause is structural, not a
  layout bug. `,begin-vspace:e = ` is a **fallback** statement (no derivable
  arity), and in a fallback stream a newline is a statement *boundary* — the
  Tier-2 residue. So `\tl_if_empty:nTF …` on the next line is a *sibling
  statement* at the same base indent, not a continuation of the entry; and
  indentation is always computed, never read, so the author's step is dropped.

  Emitting +2 needs the formatter to know that `,key = ` is an *incomplete*
  entry — key-value modelling inside a stream it explicitly declines to model.
  The narrowest form is a rule like "a fallback statement whose last non-trivia
  token is `=` hangs its successor +2", which reads only non-trivia token
  content and is therefore trivia-invariant and permissible. **The open call is
  whether to have it at all**: the l3styleguide is silent on key-value dialects,
  so this is badness inventing layout for a dialect it cannot name. Upstream's
  65/87 gives the rule an empirical basis; the tenet-#1 pressure is that a
  `Keyval` content kind (see the trailing-comma entry above) would be the
  principled carrier, not a token-shape heuristic in `lower_expl_code`.

  Surfaced while fixing the sibling-coupling and all-or-nothing conditional bugs
  (issue #101); the conditional fix removed the *worse* half of this shape (the
  branch list no longer splits across two indents), leaving only the
  continuation indent itself.

- [ ] **Fold the linter's pgf picture set into the `statementBody` flag.**
  `linter::rules::is_pgf_picture_environment` (which keeps `dash-length` off
  coordinate arithmetic) and `data/signatures.json`'s `statementBody` now curate
  the same family twice — and the flag now has *three* readers (formatter
  routing, the parser's statement mode, and the linter's duplicate set), which
  strengthens the case for the fold. Merging them needs the effective signature
  scope on `RuleContext`; its lazy `user_definitions` database contains only
  file-local scans, not built-ins, project declarations, or loaded-package
  signatures. Until then the two carry cross-references and must be edited in
  step. Note the sets are not quite identical by design: the flag also names
  `scope` and `pgfonlayer`, which the linter reaches through the enclosing
  `tikzpicture` on its ancestor walk.

## Linter

### Document discovery for CLI lint

- [ ] **Load static includes for reference checks.** With only `main.tex`
  staged, `badness-lint` can miss a genuine `undefined-ref` that
  `pre-commit run --all-files` reports in the same file. An omitted
  `\input{chapter}` leaves the label namespace incomplete even when
  `chapter.tex` is on disk. Follow literal includes from the selected
  document to establish its label scope. Use the extra files as context and
  report findings on the selected files. Test both a valid reference into an
  omitted chapter and a genuinely missing label.
- [ ] **Decide how CLI lint finds the root of a selected fragment.** A
  fragment may belong to several documents. Evaluate explicit root selection
  and parent discovery before choosing how to check the fragment in each
  document's label scope.

### Conditional reasoning for duplicate checks

Extend the shared `ConditionalIndex` used by `duplicate-label` and
`duplicate-package`. Prioritize execution context and precise operand
consumption, then complete-branch coverage. Keep inference bounded and in
linter semantics, without general macro expansion or predicate-driven parser
attachment.

- [ ] **Distinguish execution contexts explicitly.** An empty conditional path
  means no tracked branch, not proven execution. Labels and package loads in
  definition bodies are still collected. Distinguish ordinary execution,
  deferred definition bodies, opaque arguments, and proven unreachable code
  before deriving stronger guarantees from their occurrences.

- [ ] **Consume actual operand tokens where their extent is provable.**
  `OpenerScan` currently counts control words. In `\ifx aa\IfFileExists...`,
  the character tokens already satisfy the operands, so the macro conditional
  must remain recognizable. Start with non-expanding operand scans such as
  `\ifx`, `\ifdefined`, and `\let`, respecting each command's token syntax.
  Retain conservative handling where expansion determines operand extent,
  including unresolved `\if` and `\ifcat` tests.

- [ ] **Combine guaranteed occurrences across complete branches.** The current
  pairwise path check requires one particular earlier occurrence to be
  guaranteed. Intersect facts at a proven exhaustive branch join so that
  alternative occurrences can jointly establish a later duplicate:

  ```tex
  \ifdefined\foo
    \label{a}
  \else
    \label{a}
  \fi
  \label{a} % A duplicate regardless of which branch ran.
  ```

  Include an empty alternative when a conditional has no `\else`. Require
  complete, recognized branch structure, and preserve the contributing source
  locations for diagnostics. This inference does not require evaluating the
  predicate.

- [ ] **Evaluate a small set of provable predicates.** Consider `\iftrue`,
  `\iffalse`, and complete literal comparisons to establish guaranteed
  occurrences and exclude unreachable ones. Make assumptions about command
  meanings explicit, account for recognized redefinitions, and fall back to
  unknown when those assumptions cannot be justified.

Leave correlation between separate tests for later. Identical predicate text
does not establish an identical result: intervening definitions, assignments,
or unknown macro calls can change the tested state. Correlation needs evidence
that the relevant state remains unchanged.

### expl3 semantic linting

Investigated [expltools][expltools-review] on 2026-09-18 at commit `48bc583`
(latest documented release: explcheck v0.23.2). Implement a useful subset as
native Rust rules over the existing CST, using explcheck as a differential
reference. Its [semantic checks][explcheck-semantics] are the main opportunity:
Badness already has expl3 tokenization, argspec-directed argument attachment,
statement recognition, and formatting. Completion now collects literal expl3
definitions and variants separately from argument signatures. Definition
navigation and semantic resolution remain open.

- [x] **Start with three report-only rules over recognized calls.** Added
  `expl3-variant-type` (`T403` and `W410`), `expl3-protected-predicate` (`E404`),
  and `expl3-invalid-message-parameter` (`E425`). All three are enabled by
  default and emit warnings without fixes. They cover literal operands in
  complete calls, unexpanded function bodies, and conditional branches, without
  project-wide symbol resolution.

- [x] **Build shared semantic call-reading helpers.** `semantic::expl3::calls` reads
  attached call arguments through typed CST accessors and `semantic::expl3`,
  retaining original argspec letters. A lazy `RuleContext` index distinguishes
  executable bodies from token-list data and maps nested definition parameters
  back to source spans. Incomplete calls, expansion wrappers, unknown argument
  bodies, and ambiguous following siblings stay unknown. This adds no parser
  attachment policy, macro expansion, or catcode evaluation. Further operation
  semantics can extend this conservative foundation.

- [x] **Add deprecation and core variable checks.** Added lexical warnings
  from the pinned LaTeX3 deprecation list (W202) and checks for operand types
  (T422), constant mutation (E417/E418), and assignment scope (E420/E421).
  Variable checks cover recognized calls in the core collection, boolean, and
  numeric families. Scope warnings exempt top-level assignments.

- [x] **Report braced expl3 `N` arguments.** Added the opt-in
  `expl3-braced-n-argument` warning (W303) for recognized calls.

- [ ] **Consider expl3 argument and naming style checks.** Malformed names
  and unbraced `n` arguments remain candidates. A bare token can be a valid
  `n` argument in TeX.

- [ ] **Index expl3 definitions and uses before adding resolution checks.**
  Cover functions, generated variants, variables, constants, and messages.
  This enables undefined and unused symbol checks and message argument-count
  checks, and could also improve editor navigation and hover. Completion already
  has a conservative collector for literal control-sequence definitions; it
  does not track uses, message names, or execution order.
  Keep cross-file resolution in the root crate and generated standard-library
  facts hermetic. Missing project context and dynamically constructed names
  must remain unknown, not become diagnostics. Do not infer execution order
  from a flat definition scan.

- [ ] **Treat flow and expandability analysis as a separate, larger project.**
  Explcheck already implements several execution-order checks, including
  duplicate definitions, calls before definition, and unused functions and
  variables. Supporting these properly needs nested code segments, call and
  control-flow relationships, aliases, and explicit uncertainty. Its
  [flow-analysis document][explcheck-flow] also contains planned checks, so
  verify implementation status before treating that document as a parity
  checklist.

- [ ] **Validate each stage with positive and negative fixtures.** Use
  explcheck's examples as a behavioral reference, including nested definitions,
  escaped parameter tokens, partial applications, dynamic names, and commands
  carried as data. Cover comments, protected regions, and `.dtx` source spans.
  Native diagnostics in `.dtx` files are a useful advantage: explcheck currently
  requires extracted files. The initial investigation built Badness at
  `cf532c9` and compared eight focused examples: variant arity, protected
  predicates, message parameters, variable scope, variable type, deprecation,
  braced `N`, and unbraced `n`. Badness reported no diagnostics in all eight;
  the installed explcheck v0.17.1 flagged each intended issue. This was a small
  smoke comparison against the older installed binary, not a current-upstream
  corpus baseline; the feature assessment used the pinned source above.

[expltools-review]: https://github.com/Witiko/expltools/tree/48bc5831e3eff1ce3e3243ea5e582fead6e143da
[explcheck-semantics]: https://github.com/Witiko/expltools/blob/48bc5831e3eff1ce3e3243ea5e582fead6e143da/explcheck/doc/warnings-and-errors-04-semantic-analysis.md
[explcheck-flow]: https://github.com/Witiko/expltools/blob/48bc5831e3eff1ce3e3243ea5e582fead6e143da/explcheck/doc/warnings-and-errors-05-flow-analysis.md

### Issues

- [ ] **Prose `dash-length` FPs on index-pair and term names.** `0-1 law`,
  `1-2 plane`, `1-1 function` (22 of 25 findings in the cam-notes sweep) use an
  intentional hyphen. These are `Unsafe`-gated, so `--fix` withholds them and
  they are noise rather than corruption. Distinguishing `0-1 law` from
  `pages 5-10` statically is the open part. (The *corrupting* half of this —
  pgf/TikZ coordinate arithmetic under `--unsafe-fixes` — is fixed by the shared
  `in_pgf_picture` and `in_pgfmath_argument` gates.)

## Language server

### Feature status vs LaTeX Workshop

A second reference diff, against **LaTeX Workshop** (the dominant VS Code LaTeX
extension). It is not an LSP: its intellisense, hover, and outline are
regex-driven extension code, and its formatting and linting shell out
(latexindent/tex-fmt, ChkTeX/lacheck), so badness already leads on language
smarts. Coexistence is the deliberate story (docs `guide/editor-setup.md`):
LaTeX Workshop keeps build, PDF preview, and SyncTeX. The features it has that
badness lacks and wants are filed in the sections below, tagged *(LW)*: command
argument placeholders, graphics hover preview, a texmf bib fallback, and
surround/promote-demote code actions.
Math-preview-on-hover is the one big item needing a design decision (see
`### Hover` and Open decisions). Not adopted: `@a`-style abbreviation snippets
and two-letter environment snippets (editor-snippet territory), graphics
thumbnails inside completion items (VS Code-only), and sub/superscript history
completion (niche).

### Configuration & sync

- [ ] `workspace/diagnostic` (the workspace-wide pull)—deferred: it is a
  streaming/long-poll protocol (held-open request, per-uri result ids, partial
  results) that fits the one-shot id-bound read-job model poorly. Advertise
  `workspace_diagnostics: true` and add it once that plumbing exists; editors
  drive interactive diagnostics through `textDocument/diagnostic` meanwhile.

### Completion

Badness offers command, environment, label, cite-key, bib field/type, and file
completion (`src/completion.rs`, `src/bib/completion.rs`). texlab's completion
breadth is its biggest lead (`crates/completion/providers/`); the specialized
sources below are missing.

- [x] **Expl3 command completion.** Ship the public function/variable catalog and
  collect literal local definitions, constants, conditionals, and generated
  variants. Keep suggestions inside expl3 regions and send explicit replacement
  edits across underscores and colons. Completion facts remain separate from
  argument signatures and definition navigation.

- [ ] *(Design decision)* **Package-scoped command completion.** texlab suggests
  only commands provided by the loaded packages (a package→command component
  model). Badness's signature DB is flat (curated + CWL + scanned); scoping
  completion to `\usepackage`-loaded packages needs package→command attribution.
  Open question, not a mechanical add.

- [ ] **Command argument placeholder snippets *(LW)*, opt-in.** Environment
  completion already inserts snippet bodies with tab stops; commands could emit
  placeholders for required/optional arguments straight from the signature DB
  (`\frac{$1}{$2}`). Gate on the client's snippet capability and an editor
  setting—LaTeX Workshop's equivalent (`intellisense.argumentHint.enabled`) is
  off by default, since placeholder churn annoys as many users as it helps.

### Hover

- [ ] **Graphics preview on hover *(LW)*.** Hovering an `\includegraphics`
  argument returns hover markdown embedding the image itself
  (`![](file:///…/fig.png)`)—VS Code renders images in hover markdown. No
  rendering on our side, just a file reference: reuse the target resolution
  from `lsp/document_link.rs`; png/jpg/svg only, degrading to the resolved
  path for `.pdf`/`.eps`.

- [ ] *(Design decision)* **Math preview on hover *(LW)*.** LaTeX Workshop's
  most-loved language feature: hovering math renders it (MathJax,
  client-side); texlab lacks it too, so it is also a differentiator. Options:
  (a) skip—LaTeX Workshop covers it, and coexistence is the story; (b) render
  in the VS Code extension—breaks the thin-client principle and is VS
  Code-only; (c) server-side SVG via a Rust math renderer (ReX or similar) as
  a data-URI image in hover markdown—editor-agnostic, but ships a math layout
  engine, which is typesetting in all but name. Lean (a) for now, but leave the
  choice open until implementation constraints justify closing it; record the
  eventual rationale in the architecture documentation rather than turning
  `AGENTS.md` into a decision log.

### Code actions

- [ ] **Surround selection with environment/command *(LW)*.** LaTeX Workshop
  ships these as client-side commands; badness can host them editor-agnostically
  as code actions or `executeCommand`s alongside `changeEnvironment`
  (`lsp/code_action.rs`).

- [ ] **Section promote/demote *(LW)*.** Recursively shift sectioning levels
  across a selection (`\section` ↔ `\subsection`); the sectioning hierarchy is
  already in the signature DB, so this is a mechanical rewrite.

## Performance & hardening

- [x] **Reduce warm hover lookup cost.** Against `958fc53`, the pinned thesis
  hover median falls from 116.5 to 107.1 µs (p95: 140.0 to 129.1 µs) across
  three fresh sessions with 18,000 interleaved requests per build on the Ryzen
  9 7900. Texlab measures 80.6 µs, so this closes about one-quarter of the gap.
  Locate cursor tokens once by range, descend directly to resolved bibliography
  entries, and look up known absolute file paths before normalizing aliases.
  Hover JSON stays identical, and no cache lifetime or filesystem freshness
  checks change. The remaining profile points to label-context traversal,
  auxiliary-file lookup, and citation-field rendering. Measurements, the small
  project comparison, and validation are in `target/perf-investigation/hover/`.

- [x] **Reuse citation rename indexes and send responses directly.** Against
  `a3558a5`, the pinned thesis `Aup91` rename falls from 94.4 to 79.5 µs median
  across three fresh sessions of 300 requests on the Ryzen 9 7900, with
  identical edits in two files. A separate comparison interleaving requests
  across live builds measures 114.1 to 99.8 µs (9,000 requests per build).
  Citation renames now index only matching files, reuse a salsa-backed
  `TextBuffer` for the snapshot's exact text, and send ordinary responses
  directly to the transport writer. Diagnostics retain the main-loop version
  gate. Measurements and validation are in `target/perf-investigation/rename-fix/`.

- [x] **Reduce configuration validation cost without weakening freshness.**
  Retain config candidate and Git boundary paths, check a discovered source only
  once, and use Linux `openat2(RESOLVE_NO_SYMLINKS)` to validate an already
  canonical anchor with one open and close. Symlinks and failed or unsupported
  probes fall back to canonicalization. Warm pinned-thesis `Aup91` rename falls
  from 68.5 to 63.7 µs median against `f3ca05c` across three fresh sessions of
  1,000 requests per build on the Ryzen 9 7900; texlab measures 50.3 µs. This
  checkout now needs 13 filesystem calls per rename instead of 19. Config
  creation, edits, deletion, and Git boundary changes remain checked on every
  request without depending on client watchers. The incoming worker handoff
  still preserves write ordering and declaration publication. Measurements and
  validation are in `target/perf-investigation/config-validation/`.

- [x] **Reduce large-file formatting memory and measure scaling.** On a
  Ryzen 9 7900, the release CLI's median peak RSS fell from 1.34 to 0.97 GiB
  (27%) and wall time fell from 8.03 to 6.94 s (14%) across five paired runs
  against `84c2570`. The input was the 29.7 MB Stacks book generated with
  `make tmp/book.tex` at `a04446e`. Parser events and formatter layout nodes
  each take half as much space. Token validation and docstrip detection
  share a traversal, and the printer uses the break information already
  stored in groups. Run `BADNESS_BENCH_SCALING=1 task bench:micro` to measure
  one environment with 1,000 to 32,000 paragraphs. See
  `target/perf-investigation/book-memory/` for measurements and validation.
  [Issue #240](https://github.com/jolars/badness/issues/240)

- [ ] **Borrowed token text, maybe.** Tokens are `SmolStr`
  (`Token` in `parser/lexer.rs`, same in `bib/lexer.rs`), so short tokens are
  already allocation-free and the fatou-sized win (-60% lexing from `&'src str`
  tokens) does not transfer wholesale. The payoff concentrates in the
  pathologically long tokens (`VERBATIM_BODY`, `VERB`), and the conversion is
  blocked on the half-dozen sites that push constant literals instead of input
  slices (`push_env_delimiter`, the braced-verb path, the synthesized `%`
  pushes) — each provably corresponds to contiguous input bytes, so they can be
  rewritten to slice. Measure with a lexer-only bench first (arity's
  workload-stratified `benches/lex.rs` is the template); do this last, if at all.

- [ ] **Deeply nested CST construction is quadratic in rowan's cache
  rehashing.** Parser-only timing on `{` repeated around `x` grows from 60.5 ms
  at depth 1000 to 231.2 ms at depth 2000 (3.82x, debug build, enlarged test
  stack). A perf profile attributes 17.5% self-time to
  `FxHasher::add_to_hash` and 15.0% to `rowan::green::node_cache::node_hash`.
  Rowan 0.17's `NodeCache::node` carries a precomputed child hash for ordinary
  lookup, but the `insert_with_hasher` callback recursively hashes a stored
  green subtree when hashbrown grows the table; a depth chain therefore
  rehashes progressively longer prefixes. Check newer rowan releases and raise
  this upstream before adding a local cache fork. Do not disable green-node
  interning without measuring the memory regression. Once fixed, verify
  parser-only brace-depth scaling in a benchmark, using a larger thread stack
  so the measurement reaches its asymptotic regime.

- [ ] **Mine the `latexindent` corpus for construct coverage** (human-in-the-loop,
  ongoing). Skill: `.agents/skills/formatter-fixture/`. The corpus is read as a
  coverage map — which constructs occur and in what shapes — and **latexindent
  itself is the taste reference we check each construct against**: 711 of its
  test files are named for the upstream issue that produced them, across 127
  distinct issues, so its answers carry a decade of real user pushback.
  Never a byte-target: it is an indenter that preserves author breaks and
  never touches intra-line spacing, where we reflow and own layout. But every
  divergence gets a verdict (corroborates / explained / no opinion /
  unexplained), and an *unexplained* one blocks the fixture until it is worked
  out — that is where our rule is usually wrong. Run it at default settings
  (`latexindent probe.tex`, no `-s`) on a hand-authored probe; the committed
  `*-mod*.tex` files are one YAML stack's answer with `-m` on, not its own
  judgment. Measured gaps against the 287 existing
  slugs: `items` (157 files) and bare/named brace groups are no longer thin;
  re-measure before trusting any gap list here. Beamer item
  overlays are covered by `list_item_overlay_prefix`. `mand-args` /
  `opt-and-mand-args` / `environments` yielded `begin_tail_is_body` — content the
  greedy parser attaches to `BEGIN` past the declared arity is body, not header —
  which closed a Tier-1 lone-newline read *and* a column-0 indentation bug; the
  rest of those three families is still open. `filecontents` is
  done (`filecontents_protected_body`) — it was purely a protected-region
  question, and the survey found no defect: the sharp edge it now pins is that a
  verbatim-body environment's `\begin` line must never break under width
  pressure, since it defines where the protected body starts and `filecontents`'s
  optional is `Keyval` (which elsewhere licenses a comma split).
  `environment_leading_body_command` pins that a command after a completed
  `BEGIN` header starts the indented body even when authored on the header line;
  `environment_argument_comment_barrier` pins that a trailing comment between
  declared environment arguments forces a safe, indented mandatory-argument
  continuation while a following optional remains unindented;
  `environment_argument_comment_slots` pins the positional counterpart: omitted
  optionals do not keep a completed commented header open, its greedy tail joins
  ordinary body reflow, and a genuinely pending mandatory remains a header
  continuation;
  `environment_argument_blank_lines` pins paragraph breaks inside declared `+m`
  arguments and the source-proven mixed `+O`/mandatory shape. The parser admits
  the long optional only when both `[…]{…}` junctions are tight, without using
  signature arity; the formatter preserves an optional-edge paragraph so the
  block layout remains typeset-safe and fixed-point stable;
  `environment_argument_escaped_delimiters` pins that only an outer declared
  group participates in slot matching, so inner `\{...\}` control symbols and
  `\[...\]` display math cannot end or invent an argument; it also keeps the
  ordinary and commented paths in lockstep when normalizing pre-slot gaps;
  `environment_special_character_names` pins full-name pairing and ordinary
  framing for names containing `@` and `*`, or spanning lexer tokens at `_`;
  `environment_omitted_optional_slots` pins positional `BEGIN` header matching:
  omitted optional slots are skipped, and the first separated group after the
  supplied arguments is body rather than another header argument;
  `environment_inline_prose_boundaries` pins that an environment expanded as a
  block closes its line before following prose, removing the prior space-versus-
  newline dependency while keeping a trailing comment on the closer;
  `display_math_prose_boundaries` pins the analogous boundary for display math
  in ordinary and proven prose, while opaque arguments preserve a glued suffix
  because inserting whitespace could change their token sequence;
  `environment_keyval_group_splits_entries` pins that tabularray's curated
  mandatory inner specification segments at top-level commas under width while
  nested commas stay sealed and comment-bearing groups take the shared keyval
  block fallback;
  `inline_command_argument_glue` pins that collapsible trivia before matched
  arguments of a curated inline prose command is removed under ordinary prose
  and prose-argument reflow, while a trailing comment remains a hard barrier;
  `optional_nested_commands` pins textual optional wrapping around nested
  commands and brace-protected optionals, with comment binding and mandatory-body
  paragraph breaks preserved;
  standalone or trivia-separated paragraph-spanning optionals remain blocked on
  a source-shape parser proof. Re-measure the remaining environment and argument
  shapes before choosing the next distinct target.
  Sectioning/`headings` is done (two slugs, and the Tier-1 lone-newline
  bug that lived there). `ifelsefi` (402 files) is done too, via the
  `CONDITIONAL` node under *Parser* and eight fixtures — do not re-derive a
  formatter-only rule for it, the survey already showed every such rule is
  trivia-reading, typeset-unsafe, or lopsided.

## Editor integration

texlab bundles PDF-workflow features. Only position mapping (no typesetting by
badness) is admissible; the rest are explicit non-goals recorded here so they are
not re-proposed. Forward and inverse search ship today
(`lsp/forward_search.rs`, `ipc.rs`, `badness inverse-search`) without badness
parsing SyncTeX at all — every SyncTeX-aware viewer links libsynctex and so takes
a file and a line, never a coordinate.

- [ ] *(Design decision)* **Native `.synctex.gz` reader.** Would let forward
  search drive viewers with *no* SyncTeX support at all by resolving a page
  number (qpdfview, a browser), and report an honest `Failure` when a line
  produces no output instead of launching a viewer onto nothing. Costs a gzip
  dependency, a parser with real traps (compressed `,=` points, `Input:` lines
  interleaved mid-file, `./`-segment path matching, leaf-vs-enclosing-box lookup
  semantics), and a fixture corpus validated against the `synctex` CLI with no
  existing oracle to lean on. The seam is already in place: `SearchTarget` in,
  `ForwardSearchStatus` out — a backend behind it changes no LSP surface, no
  `[build]` key, and no config. Not worth it until a page-only viewer is a real
  target.

## BibTeX/BibLaTeX

- [x] **`task bib-error-compat`: Biber as a `.bib` error oracle.** Compare
  syntax acceptance per corpus file with a local Biber installation.

- [ ] Cross-file `undefined-string`: a `@string` defined in one `.bib` and used
  in another resolves only once a project-level `@string` union exists (today
  single-file-sound, same caveat as `unused-string`).

- [ ] `unused-entry`: a `.bib` entry never targeted by any `\cite`-family
  command, project-aware behind the same closed+rooted namespace gate as
  `unreferenced-label`/`undefined-ref` (the bib linter has `unused-string` but no
  `unused-entry`). Report-only. texlab: `UnusedEntry`.

- [ ] Bib document-symbol outline completeness: `src/bib/outline.rs` surfaces
  regular entries only; consider `@string`/`@preamble`/`@comment` blocks (and a
  richer `SymbolKind`/detail).

- [ ] **`subfiles`' `\subfix` wrapper opens the citation namespace.** The
  package's path fixer is the idiomatic way a subfile names a shared resource
  (`\addbibresource{\subfix{references.bib}}`), but a macro inside the group
  makes `nth_group_text` return `None`, so the target is `BibTarget::Dynamic`
  and the whole component goes open — silently disabling `undefined-citation`
  project-wide for exactly the projects issue #112 was about. Conservative (a
  loss of coverage, never a false positive), hence not urgent. Unwrapping it is
  a *shape* fact, not meaning — `\subfix{p}` is transparent by construction, the
  same class of static recognition as the `subfiles` class-option gate — so it
  keeps parser text-purity; the open part is where the unwrap belongs so
  `include.rs`, `document_link`, and completion cannot drift on it.

- [ ] **`project::package` does not collapse `.`/`..` in load targets.**
  `include.rs`'s resolvers now normalize lexically (`resolve_against`), so
  `\input{../shared}` and a `subfiles` parent resolve; `package.rs`'s `resolve`
  still does not, so `\usepackage{../mypkg}` never matches a member and its
  signatures stay out of scope. Benign (a missing local scope, not a wrong one)
  and a separate subsystem, so it was left out of the #112 fix. Lift the helper
  to `project.rs` when touching it.

- [ ] **Central-bib fallback via the texmf index *(LW)*.** LaTeX Workshop
  resolves `\bibliography{refs}` through `kpsewhich` (plus a `bibDirs`
  setting) for users who keep one master `.bib` in their texmf tree. Extend
  citation resolution to fall back to the read-only texmf index
  (`project::texmf`) for bib paths that don't resolve project-locally.
  LSP-only, sanctioned by the AGENTS.md environment-awareness tiers
  (completion, hover, go-to-definition); the `undefined-citation` lint and the
  CLI stay hermetic and project-local.

## CST / AST / trivia

- [ ] **[low, latent] No `SyntaxNodePtr`/`AstPtr`.** RA stashes stable node
  pointers in salsa data to re-resolve across reparses; badness sidesteps this by
  storing the `GreenNode` directly and carrying diagnostics as byte-ranges, so
  the need has not arisen. Latent: a future feature that must stash a *stable
  node identity* in a salsa query (resolving a completion/hover target to a
  specific node across edits) has no primitive for it, and byte-ranges alone do
  not survive edits.

- [ ] **Mark the free-function AST shims `#[deprecated]`** (or file the
  removal issue) once the formatter/linter call sites migrate — two parallel
  APIs for the same reads with no forcing function is a standing invitation
  for new code to pick the wrong one.
