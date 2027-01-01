//! Formatter fixtures and invariant tests.
//!
//! Exact output is pinned by `tests/fixtures/formatter/<name>/{input,expected}.tex`.
//! Every case also checks idempotence and preservation of non-trivia content.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use badness_formatter::declarations::{Declarations, ResolvedDeclarations};
use badness_formatter::formatter::{
    FormatError, FormatStyle, ItemIndent, LatexFormatOptions, LineEnding, MathWrap,
    SentenceOptions, WrapMode, format, format_node, format_node_range_with_signatures,
    format_node_selection, format_node_selection_with_options, format_node_with_options,
    format_with_declarations_sentence, format_with_options, format_with_style,
    format_with_style_flavored, format_with_style_flavored_sentence, perturb,
};
use badness_formatter::parser::{
    LatexFlavor, LexConfig, parse, parse_with_declarations, parse_with_flavor, reconstruct,
};
use badness_formatter::rowan::{GreenNodeBuilder, TextRange, TextSize};
use badness_formatter::semantic::{SignatureDb, scan_definitions};
use badness_formatter::syntax::{SyntaxKind, SyntaxNode};

/// Every `%` comment in `text`, in document order, trailing whitespace trimmed
/// (the printer may drop a comment's trailing spaces along with the line's).
///
/// `DOC_MARGIN` and `GUARD` are deliberately excluded: a `.dtx` margin is
/// re-synthesized per output line by the doc-paragraph reflow, so its *count* is
/// layout, not content. A `COMMENT` never is.
fn comment_texts(text: &str, config: LexConfig) -> Vec<String> {
    parse_with_flavor(text, config)
        .syntax()
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| token.kind() == SyntaxKind::COMMENT)
        .map(|token| token.text().trim_end().to_string())
        .collect()
}

/// Check the formatter invariants for a single clean-parsing input under
/// `style` and `config`, returning a description of the first violation
/// instead of panicking - the corpus sweep aggregates results against the
/// known-failure registry. Inputs the parser rejects are out of scope for the
/// formatter (it refuses them), so the caller filters those out.
fn check_format_invariants(
    input: &str,
    style: FormatStyle,
    config: LexConfig,
) -> Result<(), String> {
    check_format_invariants_with(input, config, |s| {
        format_with_style_flavored(s, style, config)
    })
}

/// [`check_format_invariants`] over an explicit formatting function, so the same
/// oracle can be run on a pipeline the default entry cannot express - today, one
/// parsing under a project's [declarations](badness_parser::declarations).
///
/// The helper *parses* (for the non-trivia, comment, and losslessness oracles)
/// declaration-blind on purpose: every one compares a projection of the input
/// against the same projection of the output, so a reading both sides share is a
/// valid oracle whether or not it is the reading `fmt` used.
fn check_format_invariants_with(
    input: &str,
    config: LexConfig,
    fmt: impl Fn(&str) -> Result<String, FormatError>,
) -> Result<(), String> {
    let formatted = fmt(input).map_err(|e| format!("clean input failed to format: {e}"))?;

    // Whitespace-only: the formatter changes only trivia, never a non-trivia
    // token (tenet 1 - content rewrites are linter autofixes, not layout). The
    // input is compared with a guaranteed final newline, since the formatter's
    // "exactly one trailing newline" rule is a defined trivia normalization (and
    // for the degenerate trailing-`\` input it folds the newline into a
    // `\<newline>` control symbol - the final-newline rule, not a rewrite).
    if perturb::nontrivia_content(&formatted, config)
        != perturb::nontrivia_content(&format!("{input}\n"), config)
    {
        return Err("format changed non-trivia content".to_string());
    }

    // Comments are a *protected region*: the formatter decides which line a `%`
    // lands on, but never drops, duplicates, reorders, or rewrites one. The oracle
    // above cannot see this - a comment is trivia to the CST, so a dropped comment
    // leaves non-trivia content untouched. It is a real failure mode, not a
    // hypothetical: a lowering that walks a node's *expected* children (branches
    // and a closer) silently loses a `DOC_COMMENT` the grammar bound into it.
    // The sequence is compared in document order, since LaTeX comments ride their
    // line and never reorder (unlike the `.bib` side's multiset).
    if comment_texts(&formatted, config) != comment_texts(input, config) {
        return Err(format!(
            "format changed the document's comments:\n--- before ---\n{:?}\n--- after ---\n{:?}",
            comment_texts(input, config),
            comment_texts(&formatted, config)
        ));
    }

    // Idempotence: fmt(fmt(x)) == fmt(x).
    match fmt(&formatted) {
        Err(e) => return Err(format!("formatted output failed to re-format: {e}")),
        Ok(twice) if twice != formatted => {
            return Err(format!(
                "format is not idempotent:\n--- once ---\n{formatted}\n--- twice ---\n{twice}"
            ));
        }
        Ok(_) => {}
    }

    // The formatted output is itself a clean, lossless document.
    if !parse_with_flavor(&formatted, config).errors().is_empty() {
        return Err("formatted output does not parse without diagnostics".to_string());
    }
    let roundtrip = parse_with_flavor(&formatted, config).syntax().to_string();
    if roundtrip != formatted {
        return Err("formatted output does not round-trip losslessly".to_string());
    }

    // Trivia convergence (strictly stronger than idempotence): every
    // TeX-identical newline<->space perturbation must format to a fixed point
    // upholding the invariants. Valid under every wrap mode - Tier-2 modes owe
    // convergence too (`formatter.md` section Trivia-invariant layout).
    match perturb::check_trivia_convergence(
        input,
        config,
        perturb::DEFAULT_SINGLE_FLIP_SAMPLES,
        |s| fmt(s).map_err(|e| e.to_string()),
    ) {
        // A dropped variant means a parser shape gate is newline-sensitive at
        // one of the swapped gaps, silently shrinking oracle coverage.
        Ok(report) if report.dropped_unsafe > 0 => {
            return Err(format!(
                "trivia oracle dropped {} unsafe variant(s) — a parser shape gate is \
                 newline-sensitive",
                report.dropped_unsafe
            ));
        }
        Ok(_) => {}
        Err(perturb::ConvergenceError::Original(e)) => {
            return Err(format!("trivia oracle could not format the original: {e}"));
        }
        Err(perturb::ConvergenceError::Violation(f)) => {
            return Err(format!(
                "trivia perturbation broke an invariant ({}, variant {}):\n--- perturbed input ---\n{}\n--- once ---\n{}\n--- twice ---\n{}",
                f.reason, f.label, f.perturbed_input, f.once, f.twice
            ));
        }
    }

    Ok(())
}

/// Assert the formatter invariants (including the trivia oracle for reflow
/// styles) under an explicit style, for the LaTeX `Document` flavor.
fn assert_format_invariants_with_style(input: &str, style: FormatStyle) {
    if let Err(msg) = check_format_invariants(input, style, LatexFlavor::Document.into()) {
        panic!("{msg}\nfor input: {input:?}");
    }
}

/// [`assert_format_invariants_with_style`] at the default style - what every
/// pre-existing call site uses.
fn assert_format_invariants(input: &str) {
    assert_format_invariants_with_style(input, FormatStyle::default());
}

/// The clean-parsing subset of the roundtrip unit corpus (mirrors
/// `tests/roundtrip.rs`). Cases with parser diagnostics are excluded - the
/// formatter only operates on input the parser accepts.
const CLEAN_CASES: &[&str] = &[
    "",
    "hello world",
    r"\section{Introduction}",
    r"$x^2 + y_i = \frac{1}{2}$",
    // Structured math: scripts, a single-token braced script (kept verbatim), a
    // multi-char braced script, a group base, and display math - the lowering must
    // keep all invariants (idempotent, clean, lossless).
    r"$x^{2} + a_i^{n+1} + {a+b}^2$",
    // Operators inside a coalesced `WORD` are classified as virtual atoms and
    // spaced (`a+2*1^5` -> `a + 2 * 1^5`); unary signs stay tight (`-x`, `x=-b`).
    r"$a+2*1^5$ and $x=-b$ and $-x+1$ and $2*-1$ and $a<=b$",
    r"\[ x ^ 2 \quad y_\alpha \]",
    // Nested, scripted delimiter pairs and a control-word delimiter.
    r"$\left[ \left( a \right) \right]^2 + \left\langle x \right\rangle$",
    "a % comment\nb",
    // This comment attaches directly to the conditional. Checking its
    // preservation catches loss outside the branch subtrees.
    "% why\n\\ifnum1>0 a \\else b \\fi\n",
    r"\begin{itemize}\item one\end{itemize}",
    // Beamer overlay syntax belongs to the item marker; include the action form,
    // a following label, and a glued comment in the full trivia-convergence oracle.
    "\\begin{itemize}\n\\item<2-| alert@3>[Note]%\nLater.\n\\end{itemize}\n",
    // Own-line `%`s in a list body (issue #48): a multi-line comment run bound
    // leading into the next `\item`, and a floating comment isolated between
    // blank lines - neither may glue onto neighbouring content, and both must
    // stay idempotent.
    "\\begin{itemize}\n\\item a\n% one\n% two\n\\item b\n\\end{itemize}\n",
    "\\begin{itemize}\n\\item a\n\n% c\n\n\\item b\n\\end{itemize}\n",
    "unicode: café — naïve ∑∫ 𝕏",
    r"\\ \{ \} \% \, \;",
    "trailing backslash \\",
    "[opt] {req} & # ~ ^_",
    // Nested argument ownership must survive trivia perturbations, including
    // the comment fallback and the mandatory body's paragraph boundary.
    include_str!("fixtures/formatter/optional_nested_commands/input.tex"),
    // Trivia perturbations must preserve comment binding around real and
    // commented-out environment delimiters.
    include_str!("fixtures/formatter/environment_delimiters_in_comments/input.tex"),
    "no final newline",
    "para one\n\npara two\n",
    // Signature-DB-aware environment headers: a declared argument glued onto the
    // `\begin` line, an already-inline one, an optional argument, and an unknown
    // environment (generic path). Invariants must hold for all.
    "\\begin{tabular}\n{cc}\nx & y\n\\end{tabular}\n",
    "\\begin{tabular}{cc}\nx & y\n\\end{tabular}\n",
    "\\begin{minipage}[t]{4cm}\ntext\n\\end{minipage}\n",
    "\\begin{myenv}\n{cc}\nbody\n\\end{myenv}\n",
    // Argument-taking verbatim environment: args structured, body opaque.
    "\\begin{minted}[frame=single]{python}\nprint(\"$x$\")  # raw\n\\end{minted}\n",
    // Verbatim-argument commands: brace and delimiter forms, a leading-arg
    // command, and - crucially - a brace argument that spans a line break, which
    // must be emitted whole (not truncated at its newline).
    r"see \url{http://x.com/a_b} and \code{$x_y$} inline",
    r"\lstinline|a_$b$_c| then \mintinline{python}{x = $1}",
    r"see \href{https://example.test/a%20b}{visible \emph{text}} inline",
    r"see \href[page=2]{file:a%20b.pdf}{page two} inline",
    "given by \\code{\nmulti-line $verbatim$ body with a_b} and more text here\n",
    // A comment-only line inside an alignment is kept as a passthrough line between
    // the grid rows (not a cell, not counted toward column widths); the invariants
    // (idempotent, clean, lossless) must still hold.
    "\\begin{aligned}\n & a & & b \\\\\n % & long commented-out row & & y \\\\\n & c & & d \\\\\n\\end{aligned}\n",
];

#[test]
fn inactive_input_stays_verbatim() {
    for end in [r"\begin{document}Hello\end{document}", r"\endinput"] {
        let suffix = "\n\n  a     b {\n\\end{document}\n";
        let input = format!("{end}{suffix}");
        let output = format(&input).unwrap();
        assert!(output.ends_with(suffix), "{output:?}");
        assert_eq!(format(&output).unwrap(), output);
    }
}

#[test]
fn format_invariants_units() {
    for case in CLEAN_CASES {
        // Guard: every listed case must parse cleanly, else it does not belong.
        assert!(
            parse(case).errors().is_empty(),
            "CLEAN_CASES must parse without diagnostics: {case:?}"
        );
        assert_format_invariants(case);
    }
}

/// In-region `BracketPolicy` audit pins beyond the
/// `expl_bracket_attachment` fixture: the abutting-sensitive gates. Inside an
/// expl3 region `\begin`/`\end` are plain commands (the issue-#60 carve-out),
/// so the curated math `\begin`'s `Tight` policy is unreachable in-region and a
/// next-line `[` attaches greedily. Outside a region `Tight` reads flush-ness,
/// which the header layout preserves in both directions. In math a command is
/// lowered as one verbatim atom, so no layout can touch its `[` junction.
#[test]
fn bracket_attachment_stability() {
    // In-region: the demoted `\begin{align}`'s next-line `[a]` attaches under
    // Greedy and must survive relayout.
    assert_format_invariants(
        "\\ExplSyntaxOn\n\\begin{align}\n[a]_1 &= b\n\\end{align}\n\\ExplSyntaxOff\n",
    );
    // Tight, flush-attached: the header keeps `\begin{align}[a]` glued - a gap
    // opened here would detach the optional on the next pass.
    let flush = "\\begin{align}[a]_1 &= b \\\\ c &= d\n\\end{align}\n";
    let out = format(flush).unwrap();
    assert!(
        out.contains("\\begin{align}[a]"),
        "flush Tight optional must stay flush: {out:?}"
    );
    assert_format_invariants(flush);
    // Tight, next-line: the unattached `[a]` must never glue flush onto the
    // header - that would attach it on the next pass.
    let detached = "\\begin{align}\n[a]_1 &= b \\\\ c &= d\n\\end{align}\n";
    let out = format(detached).unwrap();
    assert!(
        !out.contains("\\begin{align}["),
        "unattached bracket must not glue flush: {out:?}"
    );
    assert_format_invariants(detached);
    // In-region math: `\sqrt[3]` stays tight inside its verbatim command atom,
    // and the spaced bare `[ x ]` keeps its authored gap.
    assert_format_invariants(
        "\\ExplSyntaxOn\n\\tl_set:Nn \\l_tmpa_tl { $ \\bE [ x ] + \\sqrt[3]{x} $ }\n\\ExplSyntaxOff\n",
    );
}

/// The widths the corpus invariants sweep runs at. Every layout hybrid is a
/// column-arithmetic accident, so widths multiply detection.
const SWEEP_WIDTHS: &[usize] = &[60, 72, 80, 100, 120];

/// Corpus files known to violate an invariant at one or more sweep widths -
/// the in-repo mirror of the corpus failure inventory. A registered file is
/// asserted to *fail* somewhere in the sweep, so a fix in a later stage forces
/// the entry's removal; an unregistered failure panics with the details. The
/// third field is a substring every observed failure message must contain, so
/// a registration masks only its recorded failure mode - a *new, unrelated*
/// regression in a registered file still panics. Never weaken the oracle to
/// shrink this list.
const KNOWN_INVARIANT_FAILURES: &[(&str, &str, &str)] = &[];

/// Run the invariants sweep over one corpus file, panicking on any
/// unregistered failure, any registered file that no longer fails, and any
/// registered file whose failure does not match its recorded mode.
fn sweep_corpus_file(name: &str, text: &str, config: LexConfig) {
    let registered = KNOWN_INVARIANT_FAILURES.iter().find(|(n, _, _)| *n == name);
    let mut failures: Vec<String> = Vec::new();
    for &width in SWEEP_WIDTHS {
        let style = FormatStyle::default().with_line_width(width);
        if let Err(msg) = check_format_invariants(text, style, config) {
            failures.push(format!("width {width}: {msg}"));
        }
    }
    match registered {
        Some((_, why, matches)) => {
            assert!(
                !failures.is_empty(),
                "{name} is registered in KNOWN_INVARIANT_FAILURES ({why}) but passes the whole \
                 sweep — remove its entry"
            );
            let unrelated: Vec<&String> =
                failures.iter().filter(|f| !f.contains(matches)).collect();
            assert!(
                unrelated.is_empty(),
                "{name} is registered in KNOWN_INVARIANT_FAILURES ({why}), but these failures do \
                 not match its recorded mode ({matches:?}) — a new, unrelated regression:\n{}",
                unrelated
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
        None => assert!(
            failures.is_empty(),
            "unregistered invariant failure(s) in {name}:\n{}",
            failures.join("\n")
        ),
    }
}

/// Shapes whose layout satisfies the **strict** trivia-invariance contract:
/// `fmt(perturbed) == fmt(original)` for every TeX-identical
/// newline<->space perturbation, i.e. layout that reads none of the unsafe
/// predicate anywhere in the shape.
///
/// This is an **allowlist, not a ratchet** - unlike [`KNOWN_INVARIANT_FAILURES`],
/// which asserts registered files still *fail* and so forces its own pruning,
/// this list can only prove the shapes on it stay invariant. It cannot discover
/// newly invariant shapes, which must be added manually.
///
/// The convergence oracle in [`check_format_invariants`] cannot stand in for
/// this. It accepts deliberate authored-break preservation by construction, so
/// a layout decision keyed on the unsafe predicate is invisible to it - both
/// spellings are self-consistent fixed points. `badness debug format --checks
/// trivia-strict` is the surveying form of the same oracle.
const STRICT_TRIVIA_INVARIANT_SHAPES: &[(&str, &str)] = &[
    ("reflowed-prose", "alpha\nbeta gamma\n"),
    (
        // Every head has derivable arity, so segmentation is structural and a
        // swap anywhere in the stream formats back to identical bytes - the
        // exact gap that was the `SplitAtNewlines` violation.
        "expl3-structural-statements",
        "\\ExplSyntaxOn\n\\tl_new:N \\l_tmpa_tl\n\\tl_new:N \\l_tmpb_tl\n\\ExplSyntaxOff\n",
    ),
    (
        // An `Npn` definition (single-token slot, shape-scanned parameter text,
        // peeled body group) is one structural call unit, so the authored break
        // before its body carries no layout weight.
        "expl3-structural-definition",
        "\\ExplSyntaxOn\n\\cs_new:Npn \\demo_foo:n #1\n  { \\demo_use:n {#1} }\n\
         \\cs_new:Nn \\demo_bar:n { \\demo_use:n { x } }\n\\ExplSyntaxOff\n",
    ),
    (
        // Curated block commands are intercepted as block-level statements
        // (`CommandSig::block`), so the authored break between them carries no
        // layout weight - the exact gap that was the command-only-line rule's
        // violation. The prose tail proves the boundary between a block
        // statement and reflowed prose is invariant too.
        "command-block-lines",
        "\\usepackage{a}\n\\usepackage{b}\n\\title{Short Title}\nalpha\nbeta gamma\n",
    ),
    (
        // Opaque brace groups are width-driven (`lower_opaque_group`), so a
        // gap inside a group carries no layout weight - the exact read that
        // was the `GROUP` arm's `spans_multiple_lines` violation. The prose
        // around the group keeps every line off the command-only residue.
        "opaque-group-inline",
        "alpha {a b} beta gamma\n",
    ),
    (
        // The nested form: an inner group's gap is the inner fill's business
        // and the outer group re-measures identically either way.
        "opaque-group-nested",
        "alpha {a {b c} d} beta\n",
    ),
    (
        // A segmentable optional's gaps (including the entry gap after the
        // comma) are width-driven; the parenthesised context keeps the bulk
        // space-to-newline variant's lines off the command-only residue.
        "optional-collapsed",
        "alpha (\\baz[a, b] x) beta gamma\n",
    ),
    (
        "math-intertext-rows",
        "\\begin{align*}\na & b\n\\intertext{hello world}\nc & d \\\\\n\\shortintertext{more text}\ne & f\n\\end{align*}\n",
    ),
];

/// Every registered shape must hold strict trivia invariance at **all** sweep
/// widths, not just the default: a shape proven invariant at 80 columns is not
/// proven at 60, since every hybrid is a column-arithmetic accident.
#[test]
fn strict_trivia_invariant_shapes_stay_invariant() {
    for (name, input) in STRICT_TRIVIA_INVARIANT_SHAPES {
        for &width in SWEEP_WIDTHS {
            let style = FormatStyle::default().with_line_width(width);
            let result = perturb::check_trivia_invariance(
                input,
                LatexFlavor::Document,
                perturb::DEFAULT_SINGLE_FLIP_SAMPLES,
                |s| format_with_style(s, style).map_err(|e| e.to_string()),
            );
            match result {
                Ok(report) => assert!(
                    report.variants_checked > 0,
                    "{name} at width {width}: no perturbation was generated, so the shape proves \
                     nothing — give it an eligible newline<->space gap"
                ),
                Err(perturb::TriviaError::Original(msg)) => {
                    panic!("{name} at width {width}: the original failed to format: {msg}")
                }
                Err(perturb::TriviaError::Violation(failure)) => panic!(
                    "{name} at width {width}: variant `{}` formatted differently — a layout \
                     decision reads the lone-newline predicate.\noriginal:\n{}\nperturbed \
                     ({}):\n{}",
                    failure.label,
                    failure.formatted_original,
                    failure.label,
                    failure.formatted_perturbed
                ),
            }
        }
    }
}

#[test]
fn format_invariants_corpus() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../badness-parser/tests/corpus");
    let mut count = 0;
    for entry in fs::read_dir(&dir).expect("read corpus dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("tex") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read corpus file");
        // The corpus may contain inputs that exercise recovery; only the
        // clean-parsing ones are in scope for the formatter.
        if parse(&text).errors().is_empty() {
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            sweep_corpus_file(&name, &text, LatexFlavor::Document.into());
            count += 1;
        }
    }
    assert!(count > 0, "no clean .tex corpus files found in {dir:?}");
}

#[test]
fn format_invariants_dtx_corpus() {
    // The `.dtx` corpus files, checked under their real docstrip lex config and
    // under `Reflow` - the sweep's default wrap and, since every file kind
    // reflows, the production default too. Same wrap as
    // `debug format --checks trivia` pins.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../badness-parser/tests/corpus");
    let config = LexConfig::from(LatexFlavor::Package).with_dtx(true);
    let mut count = 0;
    for entry in fs::read_dir(&dir).expect("read corpus dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("dtx") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read corpus file");
        if parse_with_flavor(&text, config).errors().is_empty() {
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            sweep_corpus_file(&name, &text, config);
            count += 1;
        }
    }
    assert!(count > 0, "no clean .dtx corpus files found in {dir:?}");
}

/// Each case supplies its wrap mode and width for a fixture under
/// `tests/fixtures/formatter/<name>/`. Preserve mode keeps line breaks
/// while still normalizing prose spacing. List items hang in every mode
/// (issue #82).
const FIXTURES: &[(&str, WrapMode, usize)] = &[
    // Whitespace normalization.
    (
        "whitespace_trailing_and_blank_lines",
        WrapMode::Preserve,
        80,
    ),
    ("trailing_whitespace_only", WrapMode::Preserve, 80),
    ("collapse_blank_lines", WrapMode::Preserve, 80),
    ("protected_comment_trailing_space", WrapMode::Preserve, 80),
    ("protected_verbatim", WrapMode::Preserve, 80),
    ("preserve_prose_spacing", WrapMode::Preserve, 80),
    ("issue_193_algorithm_spacing", WrapMode::Sentence, 80),
    ("algorithmic_nested", WrapMode::Reflow, 80),
    ("algorithmic_compact", WrapMode::Reflow, 80),
    ("algorithmic_uppercase", WrapMode::Reflow, 80),
    ("issue_222_label_keys", WrapMode::Reflow, 80),
    ("final_newline_added", WrapMode::Preserve, 80),
    // Environment indentation.
    ("environment_indents_body", WrapMode::Preserve, 80),
    ("nested_environments", WrapMode::Preserve, 80),
    (
        "environment_nested_minipage_paragraphs",
        WrapMode::Preserve,
        80,
    ),
    ("float_nested_minipage", WrapMode::Preserve, 80),
    ("list_item_continuation_hang", WrapMode::Preserve, 80),
    ("list_nested_comment_and_blank_line", WrapMode::Preserve, 80),
    ("issue_259_tasks", WrapMode::Reflow, 80),
    ("environment_reindents", WrapMode::Preserve, 80),
    ("environment_blank_lines_in_body", WrapMode::Preserve, 80),
    ("environment_empty_body", WrapMode::Preserve, 80),
    ("environment_begin_arguments", WrapMode::Preserve, 80),
    ("environment_argument_glued", WrapMode::Preserve, 80),
    // A structurally paired environment nested inside a command argument keeps
    // its frame at the argument-body indent and indents its own body once more.
    ("environment_in_command_argument", WrapMode::Preserve, 80),
    ("makebox_with_tabular_body", WrapMode::Reflow, 80),
    // An opaque brace group containing an environment glued to sibling content
    // stays byte-for-byte intact. Without a signature proving the body's
    // whitespace semantics, partially expanding the environment would insert
    // meaningful spaces and produce an awkward half-formatted argument.
    ("opaque_group_glued_environment", WrapMode::Reflow, 80),
    // A block environment forces its standalone brace-group parent into block
    // layout: the frame shares the group-body indent, and its body nests once
    // more. No command or environment spelling participates in the decision.
    ("environment_in_scoped_group", WrapMode::Reflow, 80),
    // Pairing reads the complete flat environment name, so punctuation and
    // lexer-token boundaries (such as `_`) do not alter ordinary framing or
    // nesting.
    ("environment_special_character_names", WrapMode::Reflow, 80),
    // An environment lowered as a block opens and closes its own lines, so
    // surrounding prose stays outside the structural frame regardless of whether
    // the author separated the closer with a space or newline. A trailing comment
    // still rides the closer because relocating it changes TeX spacing and binding.
    ("environment_inline_prose_boundaries", WrapMode::Reflow, 80),
    // Sibling environments each retain their structural frame without acquiring
    // a synthetic blank line. Authored blank lines remain paragraph boundaries,
    // and a trailing comment stays attached to the preceding closer.
    ("environment_adjacent_siblings", WrapMode::Reflow, 80),
    // Display math is a complete block in prose, so following prose starts a
    // fresh line while a trailing comment still rides the closer. Opaque
    // arguments retain glued suffix boundaries because inserting whitespace
    // there could change the argument's token sequence.
    ("display_math_prose_boundaries", WrapMode::Reflow, 80),
    // Declared arguments ordinarily glue onto the `\begin` header. A trailing
    // comment is a semantic barrier: a following mandatory argument stays in
    // the header but moves to an indented continuation line, where the comment
    // cannot consume it.
    ("environment_argument_comment_barrier", WrapMode::Reflow, 80),
    // Commented headers match declared arguments positionally: omitted optional
    // slots neither invent outstanding arity nor keep over-attached brace-shaped
    // body content out of ordinary body reflow. A genuinely pending mandatory
    // argument remains an indented header continuation.
    ("environment_argument_comment_slots", WrapMode::Reflow, 80),
    ("minipage_optional_header_comment", WrapMode::Reflow, 80),
    // Slot matching reads only each outer argument delimiter. Escaped braces and
    // display-math brackets inside an argument cannot end or create slots, and a
    // later header comment does not preserve earlier collapsible argument gaps.
    (
        "environment_argument_escaped_delimiters",
        WrapMode::Reflow,
        80,
    ),
    // Comments glued to argument delimiters retain their binding, while a
    // required slot after a closer comment remains a header continuation.
    (
        "environment_argument_delimiter_comments",
        WrapMode::Reflow,
        80,
    ),
    // Long declared arguments retain paragraph breaks, including a trailing one
    // whose presence keeps optional block lowering at a fixed point.
    ("environment_argument_blank_lines", WrapMode::Reflow, 80),
    // Textual optionals fill at existing comma-space gaps without introducing
    // spaces beside glued delimiters. Comments retain their authored binding.
    ("environment_textual_optional_edges", WrapMode::Reflow, 80),
    // Locally defined delimiter aliases inherit the target environment's list
    // and math-grid layout, nest structurally, and stay ordinary commands when
    // no closer proves the pair.
    ("env_alias_list_items", WrapMode::Reflow, 80),
    ("env_alias_math_grid", WrapMode::Reflow, 80),
    ("env_alias_nested_in_environment", WrapMode::Reflow, 80),
    ("env_alias_unpaired_unchanged", WrapMode::Reflow, 80),
    // A `statementBody` environment (the TikZ/pgf picture family) holds
    // `;`-terminated path statements, not prose. Boundaries are *structural*
    // (the parser's `STATEMENT` node, re-derived from the `;` on every parse),
    // so one statement gets one line and every continuation - a width wrap, a
    // post-comment tail, a `{label}` block - hangs one step under its head
    // (`lower_statement`). Issue #114 pinned the boundary half; the hang closes
    // Routing reads the nearest environment ancestor,
    // so an `itemize` inside a `\node` label reflows as prose.
    ("statement_body_picture_env", WrapMode::Reflow, 80),
    ("issue_273_circuitikz", WrapMode::Reflow, 80),
    // The structural boundaries and the TikZ unit model at work: two statements
    // on one authored line split, one authored across lines joins when it fits,
    // an over-long one wraps with its continuation hung at a *unit* boundary
    // (before a path operator, between segments - never inside `at (...)` or
    // between a coordinate and its operation, `semantic::tikz`), a glued
    // `;\draw` seam splits onto its own line (the statementBody whitespace-
    // safety claim, proven by `tests/typeset/statement_seams.tex`), and a run
    // with no `;` (`\tikzset`) keeps the authored-line fallback.
    ("statement_hang", WrapMode::Reflow, 40),
    ("issue_256", WrapMode::Reflow, 80),
    // A bound own-line comment is leading documentation, not the statement
    // head. Likewise, comment-terminated command-only lines before the eventual
    // TikZ statement are prefixes, not continuations. They and the head stay at
    // body indentation, while width wraps and tails after genuine mid-statement
    // comments still hang (issue #158).
    ("issue_158_statement_leading_comment", WrapMode::Reflow, 40),
    // A `%` that trails `\begin{...}` on the same source line (the space-suppression
    // idiom) rides the `\begin` header instead of dropping to its own indented
    // line; a `%` the author put on its own line is left there.
    ("environment_begin_trailing_comment", WrapMode::Reflow, 80),
    // Delimiter-like comment text must not affect environment pairing or enter
    // verbatim mode. Nested bodies still reflow, and comments keep their binding.
    ("environment_delimiters_in_comments", WrapMode::Reflow, 80),
    ("environment_nested_closing_comments", WrapMode::Reflow, 80),
    ("environment_nested_same_name", WrapMode::Reflow, 80),
    // The same `\begin`-line `%` lift for every *specialized* environment layout -
    // the alignment grid (`tabular`), math formula (`equation`), math grid
    // (`align`), list (`itemize`), and display math (`\[`), plus the empty-body
    // shapes - none of which may relocate the comment onto its own body line
    // (issue #38, second report).
    (
        "begin_trailing_comment_special_layouts",
        WrapMode::Reflow,
        80,
    ),
    // The `\begin` header ends at the last element glued to it; content greedy
    // attachment gave `BEGIN` past that is body, and indents and reflows with it
    // rather than stranding at the `\begin` column. `\begin{frame}{Title}` keeps
    // its undeclared argument on the header because the author glued it there -
    // `Glued`-versus-not is the only trivia predicate read, so a lone newline
    // never reaches the decision.
    ("begin_tail_is_body", WrapMode::Reflow, 80),
    // Once the structural `BEGIN` header ends, a following command is body even
    // when authored on the header line; it starts on the environment's first
    // indented body line with the prose that follows it.
    ("environment_leading_body_command", WrapMode::Reflow, 80),
    // A `%` run on its *own* line(s) immediately before a command or environment
    // binds *leading* into that construct (the parser's leading comment-bind) and
    // is rendered on its own line above `\section` / `\begin`, at the construct's
    // indentation - not lifted onto the header line the way a same-line `%` is.
    ("comment_binds_leading_to_construct", WrapMode::Reflow, 80),
    // A `%` glued directly onto a forced-break block (a doc-commented command, an
    // `\end{...}`) rides the block's last line instead of dropping to its own line:
    // an own-line `%` would bind *leading* into the next command on reparse and
    // cascade one line further per pass (issue #38).
    ("trailing_comment_rides_block", WrapMode::Reflow, 80),
    // The same ride when inline *whitespace* separates the `%` from the block
    // (`\newcommand{...}{...} % note` under a doc comment): the space must not strand
    // the comment on its own line, where it would re-bind as the next command's
    // doc comment on reparse (issue #54, HoTT/book `macros.tex`).
    ("trailing_comment_after_block_space", WrapMode::Reflow, 80),
    // A trailing `%` never becomes a fill atom of its own: even when the line
    // overflows the width, the comment rides the end of its line rather than
    // wrapping, which would leave an own-line `%` that re-binds as the next
    // command's doc comment on reparse and cascades one line further per pass
    // (issue #54, HoTT/book `opt-*.tex`).
    ("reflow_trailing_comment_never_wraps", WrapMode::Reflow, 80),
    // A trailing `%` on a line directly above a command (`\else % note` over
    // `\pgfmath@tokens@make{...}`) rides its line: dropping it to its own line would
    // re-bind it as the following command's doc comment on reparse and split that
    // command's glued `\word@tail` across passes (issue #64, pgf-tikz/pgf
    // `pgfmathparser.code.tex`).
    (
        "trailing_comment_rides_before_command",
        WrapMode::Reflow,
        80,
    ),
    // A class-defined verbatim environment (jss's `Code`) has its body preserved
    // byte-for-byte - never reindented or reflowed.
    ("verbatim_jss_code_environment", WrapMode::Preserve, 80),
    // Arity from a *scanned* definition (not the built-in DB): the document's own
    // `\newenvironment`/`\NewDocumentEnvironment` arg is glued onto the `\begin`.
    ("environment_user_defined_glued", WrapMode::Preserve, 80),
    ("environment_xparse_glued", WrapMode::Preserve, 80),
    // An omitted optional slot does not remain outstanding after a later
    // mandatory group matches. Once the signature is exhausted, a separated
    // brace-shaped element belongs to the body rather than the `\begin` header.
    ("environment_omitted_optional_slots", WrapMode::Reflow, 80),
    ("verbatim_in_environment", WrapMode::Preserve, 80),
    // An argument-taking verbatim environment: the `[options]` are kept verbatim on
    // the (indented) `\begin` line, while the opaque body is emitted byte-for-byte.
    ("verbatim_argument_environment", WrapMode::Preserve, 80),
    ("lstlisting_literal_environment", WrapMode::Preserve, 80),
    // `filecontents` is the verbatim-body environment whose `\begin` line *defines
    // where the body starts*, so that line may never be broken. Its optional is
    // declared `ContentKind::Keyval`, which everywhere else licenses exploding a
    // `[...]` at its commas under width pressure (`\includegraphics`); here the
    // over-long `\begin{filecontents*}[force,noheader]{...}` must stay on one line,
    // because a break would shift the first protected body byte written to the file.
    // Also pins that the `\end` marker's own indentation is *inside* `VERBATIM_BODY`
    // (hence author-preserved, not reindented with the `\begin`).
    ("filecontents_protected_body", WrapMode::Reflow, 80),
    // Group / argument indentation.
    ("group_indents_body", WrapMode::Preserve, 80),
    ("optional_indents_body", WrapMode::Preserve, 80),
    ("nested_groups", WrapMode::Preserve, 80),
    ("group_single_line_stays_inline", WrapMode::Preserve, 80),
    ("group_reindents", WrapMode::Preserve, 80),
    // A raw TeX definition's parameter text is calling syntax: delimiters before
    // the replacement group remain authored, while the replacement body uses the
    // ordinary multiline-group indentation rule.
    ("def_delimited_parameters", WrapMode::Reflow, 80),
    // A `%` glued to the open delimiter (`{%`, no newline between) rides on the
    // open-delimiter line instead of dropping to its own indented line: otherwise
    // the newline the formatter inserts after `{` becomes real whitespace inside
    // the group, turning `\textt{%\n}` (empty group) into `\textt{ }`.
    ("group_comment_rides_open_brace", WrapMode::Preserve, 80),
    ("parbox_nested_and_commented_body", WrapMode::Preserve, 80),
    // Paragraph reflow.
    ("reflow_join_short", WrapMode::Reflow, 80),
    ("reflow_wrap_to_width", WrapMode::Reflow, 40),
    ("reflow_tie_no_break", WrapMode::Reflow, 12),
    ("reflow_forced_break", WrapMode::Reflow, 80),
    ("reflow_forced_break_with_optarg", WrapMode::Reflow, 80),
    ("issue_308_linebreak", WrapMode::Reflow, 80),
    ("reflow_comment_ends_line", WrapMode::Reflow, 80),
    ("reflow_comment_own_line", WrapMode::Reflow, 80),
    ("reflow_in_environment", WrapMode::Reflow, 20),
    // Command-only lines retain their own line while surrounding prose reflows.
    ("reflow_command_lines_preserved", WrapMode::Reflow, 80),
    // The input starts on one line. The first pass wraps the command onto its
    // own line, and the next pass must keep the same breaks.
    ("reflow_command_stranded_by_width", WrapMode::Reflow, 80),
    // A paragraph-level sectioning command (`\part` ... `\subparagraph`, per the
    // signature DB's `sectioning` level) is a paragraph-separated block: one blank
    // line before it and one after it, whatever trivia the author wrote. This is
    // structural rather than an authored-newline preference, so
    // `\subsection{X}\nprose` and `\subsection{X} prose` lay out identically.
    ("sectioning_starts_own_line", WrapMode::Reflow, 80),
    // An adjacent `\label` belongs to the heading's structural unit: keep labels
    // directly below the sectioning command, then place the paragraph separator
    // after the complete heading-and-label run.
    ("sectioning_label_stays_attached", WrapMode::Reflow, 80),
    // Comments retain their attachment while section boundaries normalize: a `%`
    // on the heading's own physical line rides it, and a leading own-line `%` stays
    // with the heading, with the blank separator placed before the whole command.
    ("sectioning_blank_line_and_comment", WrapMode::Reflow, 80),
    // A curated block-level command (`CommandSig::block`: `\usepackage`,
    // `\title`, `\setlength`, ...) is a block-level statement like a heading: a
    // break before it and after it, whatever trivia the author wrote -
    // `\usepackage{a} \usepackage{b}` and the newline spelling are the same
    // bytes to the next parse, so both must lay out alike (the command-only-line
    // rule's lone-newline read, bypassed for curated commands; the residue it
    // still decides for is sanctioned Tier 2).
    ("block_command_lines", WrapMode::Reflow, 80),
    // Unlike a heading, a block command glued to adjacent non-trivia keeps its
    // authored adjacency (`\ProcessOptions\relax`, `prose\setcounter{...}`):
    // breaking there materializes a space token TeX typesets, where a heading's
    // own `\par` discards the glue. Such shapes fall to the residual rule.
    ("block_command_glued_stays", WrapMode::Reflow, 80),
    // The trivia predicates the rule *may* read still hold around a block
    // command: an authored blank line survives, a trailing `%` rides its line,
    // and an own-line `%` stays own-line (binding forward as the next command's
    // `DOC_COMMENT`, whose forced-break lowering still closes the line after).
    ("block_command_blank_line_and_comment", WrapMode::Reflow, 80),
    // Under `ReflowKind::Statement` (a brace-group body) the block-statement
    // rule does not fire: `\AtBeginDocument{\setcounter{page}{1}}` stays one
    // line. Statement's Tier-2 contract is the authored line.
    ("block_command_in_brace_body_stays", WrapMode::Reflow, 80),
    // `\caption` and `\label` are deliberately not block commands: a glued
    // `\caption{...} \label{...}` pair must stay untouched.
    ("block_command_exclusions", WrapMode::Reflow, 80),
    // A *bare* block-command head - `\newcommand` in `\newcommand\foo{...}`,
    // where the control-word run break leaves every argument unattached - is
    // not intercepted: its adjacency is not pass-stable (glued to a
    // forced-break sibling the ride path strands it), so it falls to the
    // residual rule, which preserves the authored spelling either way.
    ("block_command_bare_head_residual", WrapMode::Reflow, 80),
    // A block command inside a conditional branch does not defeat the
    // all-or-nothing choice: the flat candidate is collapsed from content, so
    // `\ifdefined\x \usepackage{a} \fi` stays flat when it fits.
    ("conditional_flat_with_block_command", WrapMode::Reflow, 80),
    ("issue_286_iftex_conditional", WrapMode::Reflow, 80),
    // A paired conditional must flatten the same way with or without authored
    // line breaks.
    ("conditional_flat_when_it_fits", WrapMode::Reflow, 80),
    ("conditional_authored_breaks_rejoin", WrapMode::Reflow, 80),
    // Too wide to fit: *every* divider opens a line, never just the ones the
    // author already broke. Breaking one and not its sibling is the lopsided form
    // a per-divider rule at this layer cannot avoid.
    ("conditional_breaks_all_dividers", WrapMode::Reflow, 80),
    // `\or` is a divider like `\else` - `\ifcase` bodies would collapse into a
    // single branch otherwise.
    ("conditional_ifcase_or_branches", WrapMode::Reflow, 80),
    // A `%` inside a branch must end its line, so no flat candidate exists and the
    // construct is unconditionally broken. Comment *presence* is a trivia
    // predicate the formatter preserves, so layout may read it.
    ("conditional_comment_forces_break", WrapMode::Reflow, 80),
    // A divider the author glued (`\ifmmode y\else z\fi`) is never broken: the
    // newline would materialize a space token TeX contributes to the horizontal
    // list - a typeset change no CST oracle can see, since whitespace is trivia to
    // them and content to TeX. Any glued divider sends the whole construct down
    // the byte-faithful path.
    ("conditional_glued_divider_stays_flat", WrapMode::Reflow, 80),
    // All-or-nothing composes: the outer construct breaks because it does not fit,
    // while the inner one fits on the line it lands on and stays flat. Neither
    // gets a body indent - the `\if` test's extent is not statically resolvable,
    // so there is no head/body split to hang one off.
    ("conditional_nested", WrapMode::Reflow, 80),
    // These forms stay on the generic command path because they do not have
    // a paired conditional structure.
    ("conditional_demoted_unchanged", WrapMode::Reflow, 80),
    // An own-line `%` run before the opener binds forward and the grammar reparents
    // it *inside* the `CONDITIONAL`, as a sibling of the branches. It must survive:
    // a lowering that walks only the branches and the closer deletes it outright,
    // and no oracle but the comment one can see that (a comment is trivia to the
    // CST, so non-trivia content is unchanged).
    ("conditional_bound_comment", WrapMode::Reflow, 80),
    // `WrapMode::Preserve` promises authored line breaks are untouched, so the
    // all-or-nothing relayout does not run there at all - it would rejoin a
    // conditional the author deliberately spread over lines.
    ("conditional_preserve_keeps_breaks", WrapMode::Preserve, 80),
    // A branch interior is laid out the way its *enclosing context* lays out the
    // same elements. In running text that means the prose reflow: the branch wraps
    // at the line width and its inter-word spacing normalizes, exactly as the same
    // words would outside the construct. No `PARAGRAPH` nests in a branch to carry
    // that lowering, so it is read off the conditional's ancestors.
    ("conditional_prose_reflows", WrapMode::Reflow, 80),
    // The mirror: inside a `\def` body the enclosing `GROUP` emits the byte-faithful
    // stream, so the branches do too and macro code keeps its authored lines.
    // Feeding this to the prose reflow is not merely cosmetic - `\ifx\\#1\\` has a
    // `LINE_BREAK` node in an operand slot, and the "a `\\` ends its line" rule
    // oscillates on it pass over pass (`pagesel.sty`).
    ("conditional_in_definition_body", WrapMode::Reflow, 80),
    // List environments (`itemize`/`enumerate`/`description`): each `\item` on
    // its own line, the body reflowed with continuation lines hanging-indented at
    // the control word's width (`\item `). A `description` `[label]` trails on the
    // first line but does *not* widen the hang, so the body keeps one left edge
    // regardless of label width (a nested list and a blank line between items are
    // both reproduced).
    ("reflow_list_hanging_indent", WrapMode::Reflow, 72),
    ("reflow_list_item_label", WrapMode::Reflow, 60),
    ("list_item_overlay_prefix", WrapMode::Reflow, 52),
    ("reflow_list_nested", WrapMode::Reflow, 50),
    ("reflow_list_blank_between_items", WrapMode::Reflow, 80),
    // An own-line `%` in a list body stays on its own line (at the item body's
    // hanging indent) instead of gluing onto the preceding content or a nested
    // `\end{...}`; a `%` run bound leading into a `\item` (the parser's
    // `DOC_COMMENT`) renders on its own line(s) above the marker at the item
    // indent (issue #48).
    ("reflow_list_comment_own_line", WrapMode::Reflow, 80),
    ("reflow_list_doc_comment_item", WrapMode::Reflow, 80),
    // Prose-argument reflow: a signature-marked prose argument reflows like a
    // paragraph - joined when short, wrapped when long. An `inline`-
    // flagged prose command (`\footnote`, `\emph`, ...) flattens into the surrounding
    // text so its body wraps as running prose with `{`/`}` glued to the adjacent
    // words; a block-level prose command (`\section`, `\caption`) block-breaks its
    // braces onto their own lines instead.
    ("reflow_prose_arg_wraps", WrapMode::Reflow, 40),
    ("reflow_prose_arg_joins_short", WrapMode::Reflow, 80),
    ("reflow_prose_arg_optional_omitted", WrapMode::Reflow, 30),
    ("inline_command_argument_glue", WrapMode::Reflow, 40),
    // Non-prose groups keep their *bytes* when they fit; width decides otherwise.
    // The over-width `\newcommand` body wraps at its authored gaps (the opener
    // stays glued - no break is invented at `{`), and the gapless `\label`
    // argument has no break opportunity at all, so it overflows as authored.
    ("reflow_non_prose_preserved", WrapMode::Reflow, 40),
    // A multi-line brace-group body (a `\newcommand` definition body) is laid out as
    // code-like *statements*: an over-long line wraps to the width - breaking before
    // a trailing `{...}` atom - instead of forcing the printer to detonate the
    // innermost nested prose group (`\textbf`'s argument), the only soft break a
    // rigid body would expose. The continuation is flush (idempotent: it re-parses as
    // a line already at the body indent).
    ("reflow_brace_body_wraps", WrapMode::Reflow, 80),
    // Statement reflow preserves the author's statement-per-line structure: two
    // `\draw ...;` lines (each carrying words, so *not* command-only) stay on their own
    // lines rather than rejoining into one fill the way prose reflow would.
    (
        "reflow_brace_body_statements_preserved",
        WrapMode::Reflow,
        80,
    ),
    // A class redefines `\section` via `\renewcommand{\section}{\secdef ...}` (jss's
    // idiom). The static scanner reads that body as arity 0, but the trust gate
    // (`semantic::define`) refuses to let a delegating redefinition downgrade the
    // curated built-in, so `\section` keeps its `prose` title: padding collapses and
    // an over-width heading still hangs and reflows.
    ("reflow_secdef_redef_keeps_prose", WrapMode::Reflow, 40),
    ("reflow_prose_arg_blank_line", WrapMode::Reflow, 40),
    ("reflow_prose_arg_nested_in_paragraph", WrapMode::Reflow, 50),
    ("reflow_inline_prose_in_paragraph", WrapMode::Reflow, 50),
    // A `[` inside a *brace* prose argument is content, not a delimiter: splicing
    // an inline prose command matched any closer, so `\emph{a [b] c}` lost its `]`
    // at default settings (whitespace-only invariant, tenet 1).
    ("reflow_bracket_in_prose_argument", WrapMode::Reflow, 80),
    ("reflow_caption_block", WrapMode::Reflow, 40),
    // A `%` at either edge of a prose argument body: glued to the opener it rides
    // the opener's line (relocating it would turn the synthesized newline after
    // `{` into a real space token inside the group), and one the body *ends* with
    // forces the group open so the closing brace takes its own line - flat, the
    // soft group rendered `\caption{%}` and commented the brace out
    // (`latexindent`'s `commands/figureValign-mod*`). Both bite only when the
    // whole body reflows to one line; any second line already forces the group.
    ("reflow_prose_arg_comment_edges", WrapMode::Reflow, 80),
    // A signature-marked token list (`\citep` and the cite family) joins the
    // paragraph fill at its top-level commas: short and author-broken forms
    // collapse identically, while a long list wraps between keys without exploding
    // the command's delimiters onto separate lines. A `%` comment inside the list
    // is not safely segmentable, so it keeps the indented block form.
    ("reflow_cite_collapses_and_flows", WrapMode::Reflow, 80),
    ("reflow_cite_comment_keeps_block", WrapMode::Reflow, 80),
    // The cross-reference family (`\ref`, `\eqref`, `\cref`, `\nameref`, ...) is
    // flagged `inline` but *not* `collapse` (a ref key is a single token where
    // interior spaces can matter). A ref isolated on its own source line flows
    // into the paragraph fill as an atom instead of being kept as a command-only
    // line, with its `{key}` left exactly as authored.
    ("reflow_ref_flows", WrapMode::Reflow, 80),
    // Optional-argument layout (issue #47): a multi-line `[...]` collapses to one
    // line when it fits the width (`\foo[a=1,\nb=2]` -> `\foo[a=1, b=2]`, the
    // interior newlines becoming spaces) and fills indented continuation lines
    // when it does not.
    ("optional_collapse_fits", WrapMode::Reflow, 30),
    // Textual optionals fill to width at existing top-level comma-space gaps.
    // The three `\wide` calls carry identical content and differ only in where
    // the author broke the line, so they must format identically.
    ("optional_expands_to_width", WrapMode::Reflow, 60),
    // Nested commands and brace-protected optionals keep their commas out of
    // the outer textual optional's split points. Comments preserve their
    // binding through fallback layout, and mandatory-body paragraphs stay apart.
    ("optional_nested_commands", WrapMode::Reflow, 48),
    // Splitting a comma the author *glued* needs the signature DB to prove the
    // argument keyval (`ContentKind::Keyval`; `axis` via the CWL `%keyvals` mark).
    // The lexer ends a `WORD` at every control sequence, so `width=\figurewidth`
    // hands the splitter a word that *opens* with the comma closing that entry -
    // it must still break there. A fitting bracket canonicalizes glued, spaced,
    // and newline-separated commas without a space; every spelling therefore uses
    // the same empty-flat/broken-newline separator and width decision.
    ("optional_keyval_splits_glued", WrapMode::Reflow, 80),
    ("issue_213_usepackage_spacing", WrapMode::Reflow, 80),
    // The mirror: a *textual* optional never gains a space, at any width. Compiling
    // both spellings shows `\item[red,green]`, a `\newcommand` default, and a
    // `\caption` short entry all typeset the inserted space, so these overflow
    // rather than split.
    ("optional_textual_keeps_glued", WrapMode::Reflow, 60),
    // With no split point at all a `[...]` stays inline and overflows; a breakable
    // group would push `[!htb]`-shaped brackets onto three lines to no gain.
    ("optional_unsplittable_overflows", WrapMode::Reflow, 80),
    // The mandatory mirror: a `{...}` the curated DB proves keyval (`\pgfkeys`,
    // `\tikzset`, `\setlist`) segments at its top-level commas instead of reflowing
    // as prose, which wrapped mid-key. The two `\pgfkeys` spellings - one line and
    // one entry per line - converge byte for byte, so the choice is width and
    // content only. A nested `.style={...}` value keeps its own commas sealed inside
    // the child `GROUP`, and a list that fits stays exactly as authored.
    ("keyval_group_splits_entries", WrapMode::Reflow, 80),
    ("issue_255", WrapMode::Reflow, 80),
    // The environment mirror: a mandatory `ContentKind::Keyval` argument on a
    // `\begin` header segments at its top-level commas too. The standard tabularray
    // environments share `O{} m +b`; their optional outer and mandatory inner
    // specifications are independent keyval slots. Nested commas stay sealed,
    // authored one-line and multiline forms converge, and a comment retains the
    // shared keyval block fallback.
    (
        "environment_keyval_group_splits_entries",
        WrapMode::Reflow,
        80,
    ),
    // A grid environment's final declared brace argument is its column preamble.
    // When whitespace separates top-level column specifications, the preamble is
    // one Wadler group: it stays inline when it fits and explodes to one spec per
    // line when it does not, rather than filling several specs onto each line.
    ("tabular_colspec_explodes_wholly", WrapMode::Reflow, 80),
    // A keyval `{...}` declines to the block form on the same preserved predicates as
    // the bracket: a `%` (which must end its line) and a blank-line `\par`, reached
    // through `segment_delimited_body`'s bail. The block form breaks after the `{`
    // even where the author glued it, which for any *other* brace group would
    // materialize a space token (`lower_bracketed`'s `open_glued`) - the keyval
    // proof is what lifts that guard, and without it the group glued its opener
    // while its closer took its own line. The blank-line half is well-formed
    // syntax that nonetheless does not run: the blank line is a `\par` token, and
    // `keyval`'s `\kv@processor@default` is not `\long`, so hyperref reports
    // "Paragraph ended before \kv@processor@default was complete" on exactly this
    // input and compiles clean without the blank line. Kept because the formatter
    // owes it losslessness and a deterministic bail either way - but it pins the
    // bail, not a shape to emulate.
    ("keyval_group_declines_on_comment", WrapMode::Reflow, 80),
    ("issue_275_keyval_comments", WrapMode::Reflow, 80),
    ("issue_280", WrapMode::Reflow, 80),
    // A dropped trailing separator (`[a, ]` / `[a,\n]`) stood for authored
    // whitespace, and an optional is textual - the space token survives as
    // trailing padding in both spellings, never deleted.
    (
        "optional_trailing_separator_keeps_padding",
        WrapMode::Reflow,
        80,
    ),
    // A bracket that declines segmentation (here: a nested group whose comment
    // forces a break) takes the indented block form unconditionally. Delimiter
    // junctions still preserve gluedness: `d}]` cannot converge with `d}\n]`,
    // because the latter carries a trailing space token inside the optional.
    ("optional_block_decline_deterministic", WrapMode::Reflow, 80),
    // Opaque brace groups under `Reflow` are width-driven (`lower_opaque_group`):
    // block-vs-inline reads width, content, and preserved predicates, never the
    // lone-newline predicate. An incidental newline erases to a space, so both
    // spellings lower identically.
    ("group_erases_incidental_newline", WrapMode::Reflow, 80),
    // The three `\newcommand` bodies carry identical content and differ only in
    // where the author broke the line - they must format identically, wrapping
    // at the width with the opener hugged (no break is invented at a glued `{`)
    // and continuations at one indent step.
    ("group_expands_to_width", WrapMode::Reflow, 40),
    // A *padded* group that exceeds the width detonates its delimiters (the
    // padding vanishes broken - the delimiter's own newline supplies the space
    // token); the single-line and multi-line spellings converge.
    ("group_padded_expands_allman", WrapMode::Reflow, 30),
    // The decline set: a blank line or a direct comment (both preserved
    // predicates) keeps today's indented block form even under `Reflow`.
    ("group_blank_line_keeps_block", WrapMode::Reflow, 80),
    ("group_comment_keeps_block", WrapMode::Reflow, 80),
    // Forced-break siblings still obey the glued-divider rule. Each group's `%`
    // forces its own block layout, but the absent gap between `}` and `{` means
    // the formatter must not insert a line break-and therefore a TeX space token-
    // at their shared boundary.
    (
        "reflow_forced_break_keeps_glued_siblings",
        WrapMode::Reflow,
        80,
    ),
    // An empty group's padding survives flat in both spellings (`{ }` = `{\n}`):
    // collapsing `{\n}` to `{}` would delete a space token TeX typesets.
    ("group_empty_keeps_space", WrapMode::Reflow, 80),
    // Group-altitude analogue of `reflow_command_stranded_by_width`: a width
    // break inside the group's fill that strands a command alone on a printed
    // line re-reads to the same layout on the next pass.
    ("group_command_stranded_by_width", WrapMode::Reflow, 40),
    // An authored newline immediately after `\\` remains hard in a plain opaque
    // argument whose command alone occupies the paragraph. Inline and macro-like
    // groups retain the ordinary fill, and a glued successor stays glued.
    ("group_linebreak_rows", WrapMode::Reflow, 80),
    // A multi-line group in a tabular cell no longer carries a forced break, so
    // the grid aligns instead of falling back to the preserved layout.
    ("grid_cell_group_joins", WrapMode::Reflow, 80),
    // A blank run at a group's *edge* erases to padding rather than declining:
    // the block form trims an edge blank away, so declining on it would key on
    // a predicate the emitter destroys (the latexindent
    // `poly-switch-blank-line` non-fixed-point family).
    ("group_edge_blank_erases", WrapMode::Reflow, 80),
    // An edge gap joins the vanish-when-broken protocol only when its flat
    // spelling is a single space; a multi-space edge (`{0    }`) rides verbatim
    // and never breaks - vanishing it would hand pass 2 a `" "` gap where
    // pass 1 measured four spaces (pgf's coil tables oscillated).
    ("group_multispace_edge_glues", WrapMode::Reflow, 40),
    // Inside a signature-proven prose argument body (`ReflowKind::ProseArg`)
    // the command-only-line residue does not fire: width alone owns the
    // layout, so an authored command-only line refills. Preserving it minted a
    // forced break only pass 2 could see, and the bit leaked upward through
    // `contains_forced_break` readers, flipping the enclosing group between
    // its inline and block forms (pgf's `\emph{... \href{...} ...}` header).
    ("prose_arg_in_group_refills", WrapMode::Reflow, 80),
    // Math formatting (Stage A): aggressive intra-math spacing - collapse runs,
    // trim just inside the delimiters, tight `^`/`_` scripts. Braces are kept
    // verbatim (dropping redundant single-token script braces is a *content*
    // rewrite, so it lives in the `redundant-script-braces` lint autofix, not the
    // layout engine). A comment inside math forces a line break so it cannot
    // swallow the closing delimiter.
    ("math_collapse_spaces", WrapMode::Preserve, 80),
    ("math_trim_delims", WrapMode::Preserve, 80),
    ("math_tight_scripts", WrapMode::Preserve, 80),
    // A single space is placed around every top-level binary/relation virtual atom,
    // with glued colon relations (`:=`, `::=`) kept as one surface atom,
    // including generated Unicode and command classes. A unary `+`/`-` with no
    // left operand stays glued (`-x`, `x=-b`, `2^{-5}`). A fully glued `/` stays
    // tight, while a gap on either side is made symmetric. Script-size punctuation
    // stays tight throughout, including nested known-math command arguments.
    // Control-word operators retain readable spacing (`a \in A`), while function
    // application glues to its opener (`\Gamma(x)`). An operator-adjacent glued
    // slash reaches its symmetric layout in the same pass (issue #143).
    // Scientific notation (`1e-5`) is deliberately not special-cased.
    ("math_op_spacing", WrapMode::Preserve, 80),
    // A minus immediately before a closing delimiter is a postfix one-sided-limit
    // marker, not an infix operator. Keep it glued in inline math, free display
    // math, and alignment-grid cells.
    ("math_postfix_left_limit", WrapMode::Preserve, 80),
    // TeX demotes a binary operator to an ordinary atom after punctuation and
    // large operators too. The sign therefore stays glued to its operand in both
    // the ordinary sequencer and the display breaker; in particular, it is not a
    // break point in an over-width display row.
    ("math_unary_after_punct_op", WrapMode::Preserve, 80),
    // Curated argument domains are positional: only known `Math` slots recurse
    // through math spacing, while `Text`, `Unknown`, and slots shadowed by a
    // scanned redefinition remain exactly as authored.
    ("math_argument_domains", WrapMode::Preserve, 80),
    ("math_argument_redefinition", WrapMode::Preserve, 80),
    // The layout engine keeps single-token script braces verbatim; it never
    // strips them (that is the `redundant-script-braces` lint autofix's job).
    ("math_keep_single_token_braces", WrapMode::Preserve, 80),
    // Braces around a script argument are likewise kept when an operator follows
    // (`a_{p}/a_{p - 2}`, `\mathcal{A}_{+}/...`): the braces stay, since a raw
    // strip here would re-glue (`a_p/a_q` re-lexes as `_{p/a}`), which is why even
    // the lint autofix withholds it.
    ("math_keep_braces_before_operator", WrapMode::Preserve, 80),
    ("math_keep_multichar_braces", WrapMode::Preserve, 80),
    ("math_comment_breaks", WrapMode::Preserve, 80),
    // Multiline inline math keeps its fitting opening fragment beside prose,
    // while consecutive own-line comments retain their line association and
    // distinct protected-comment boundaries.
    ("issue_132_math_consecutive_comments", WrapMode::Reflow, 80),
    // Display math (`\[...\]`, `$$...$$`) is a block: the delimiters land on their own
    // lines with the body collapsed and indented one level, so `\[ F \]` never
    // stays cramped on a single line the way inline `$ x $` does.
    ("math_display_block", WrapMode::Preserve, 80),
    ("math_display_dollars", WrapMode::Preserve, 80),
    // A display equation too wide for the line breaks before its top-level
    // binary/relation operators (amsmath style): the first relation stays on the
    // opening line and anchors a hanging indent, and each `+` term starts a fresh
    // continuation line aligned under the first term after `=`. Whatever fits
    // still stays on one line.
    ("math_display_break_operators", WrapMode::Preserve, 80),
    // An explicit top-level `\\` is a mandatory row divider. The operator
    // breaker declines this shape so the shared math sequencer preserves the
    // command and emits a hard break before the next row.
    ("math_display_explicit_line_break", WrapMode::Preserve, 80),
    // A chain of relations aligns in a column: the second `=` starts a fresh
    // continuation line under the first `=`, not under the first right-hand-side
    // term (the two-level rule - relations align, binaries hang under the shared
    // expression column). When an LHS-derived column would make a continuation
    // overflow, both relations fall back to the display body's base indent.
    ("math_display_break_relations", WrapMode::Preserve, 80),
    // Unequal relation spellings share both a relation column and an expression
    // column, even when each expression fits without breaking internally.
    ("math_display_expression_alignment", WrapMode::Preserve, 80),
    // Breaking at a relation does not drag the segment's binary operators along:
    // each segment's right-hand side is its own group, so a segment that fits on
    // its line stays flat (`... = \ilink ( \eta_i) - y_i` keeps `- y_i`) even when
    // the body as a whole had to break at the second `=`.
    ("math_display_break_segment_fits", WrapMode::Preserve, 80),
    // A break before a top-level binary operator does not gain a spurious space at
    // a tight command boundary (`\gamma)`, `}.` stay tight, role-aware like the
    // inline seq path), and an operator nested in parentheses is not a top-level
    // break point (the `-` of `(1 - \gamma)` must not split across lines).
    ("math_display_break_paren_tight", WrapMode::Preserve, 80),
    // The colon-relation family (`\coloneq` and friends) anchors the relation
    // column like `=` (issue #42: unrecognized, it let an interior relation
    // anchor instead, producing a bizarre deep alignment column).
    ("math_display_break_coloneq", WrapMode::Preserve, 80),
    // Breakpoints follow operator precedence: an additive `\pm` may start a
    // continuation, while the following multiplicative `\cdot` stays with its
    // term. A conditional `\mid` does not turn the condition's `=` signs into
    // an equation chain. These are the confidence-interval and AUC cases from
    // the RwR corpus.
    ("math_display_operator_precedence", WrapMode::Preserve, 80),
    // Escaped-brace and named delimiters count toward bracket depth, so a
    // relation or operator inside a set-builder `\{ ... \}` is interior: no anchor,
    // no break point. A body whose only break opportunities sit inside delimiters
    // overflows its line instead of breaking mid-set (issue #42). The `\}` of
    // `\Big \}^{1/2}` rides inside a `SCRIPTED` atom and still closes the depth.
    ("math_display_brace_delims_tight", WrapMode::Preserve, 80),
    // A multi-line left-hand side (a nested matrix environment) has no meaningful
    // flat width, so the relations anchor at the base indent and the first
    // relation breaks onto its own line instead of continuing the `\end{...}` line
    // (issue #39: the LHS's joined flat width used to become the relation column,
    // pushing the matrix bodies dozens of columns right).
    ("math_display_multiline_lhs", WrapMode::Preserve, 80),
    // A leading `\label{...}` is equation bookkeeping, not part of the formula, so it
    // lands on its own line and the math starts below it (under every wrap policy;
    // `MATH_WRAP_FIXTURES` covers preserve). The split is scoped to a *leading*
    // `\label`: a trailing one stays glued to its line.
    ("math_display_leading_label", WrapMode::Preserve, 80),
    // `\left ... \right` matched pairs: lowered tight to their delimiters (the body
    // trimmed just inside), with nesting and scripts on the whole pair. A
    // control-word delimiter (`\langle`) keeps one space so the body cannot glue
    // onto it (`\left\langlex` would re-lex as one control word).
    ("math_left_right", WrapMode::Preserve, 80),
    ("math_left_right_control_word_delim", WrapMode::Preserve, 80),
    ("math_left_right_nested_scripted", WrapMode::Preserve, 80),
    // Brackets in math are content unless they read as an optional argument
    // (issue #43): a spaced `\Big [ ... \Big ]` never becomes an OPTIONAL group
    // (no break after `[` / before `]`), a math environment's next-line
    // `[\partial_\mu V]_1` stays a row cell with its subscript, and only
    // `multlined`'s directly-abutting `[t]` attaches to its `\begin`.
    ("math_bracket_not_optional", WrapMode::Preserve, 80),
    // Alignment-aware formatting: an `align`/matrix-family environment lays its `&`
    // columns into a grid (left-aligned, single space around `&`, terminated rows
    // padded so their `\\` markers align), preserving the row break (with its
    // `[len]`). An unterminated row remains unpadded. A lone interior newline in a
    // cell is a continuation line and joins onto its aligned row. A nested
    // block environment (`aligned`, `cases`, a matrix) in the *last* cell of a row
    // keeps the grid: the cell renders multi-line, its later lines hanging at the
    // nested `\begin{...}` column (so the `\end{...}` sits directly under it), and
    // takes no part in column widths. A cell that still
    // cannot sit on the grid (a nested block before a `&`, or a blank line inside
    // the cell) falls back to the plain indented body - while a nested alignment
    // environment is still aligned in its own right.
    ("align_columns_basic", WrapMode::Preserve, 80),
    ("issue_223_tikzcd_trailing_arrows", WrapMode::Reflow, 80),
    ("issue_239_tikz_calc_coordinates", WrapMode::Reflow, 80),
    ("issue_257_tikz_statement_boundaries", WrapMode::Reflow, 80),
    ("issue_274_tikz_statement_boundaries", WrapMode::Reflow, 80),
    ("issue_276_tikz_conditional", WrapMode::Reflow, 80),
    ("issue_277_tikz_pic", WrapMode::Reflow, 80),
    ("issue_278_nested_tikz_paths", WrapMode::Reflow, 80),
    ("issue_279_tikz_group_openers", WrapMode::Reflow, 80),
    ("issue_281_tikz_path_comments", WrapMode::Reflow, 80),
    ("issue_312_tikz_empty_branch", WrapMode::Reflow, 80),
    ("issue_312_tikz_path_options_comment", WrapMode::Reflow, 80),
    ("issue_312_tikz_style_code", WrapMode::Reflow, 80),
    ("issue_201_align_leading_label", WrapMode::Sentence, 80),
    ("issue_202_math_intertext", WrapMode::Preserve, 80),
    // A user-defined (unclassified) environment with a top-level `&` grid-aligns
    // like a curated alignment env: `&` at catcode 4 is a column tab, a static
    // CST-shape fact (issue #84, `\begin{myaligned}`). Uneven columns pad, and a
    // body with only `\\` and no `&` stays generic (never gridded) - the gate keys
    // on `&`, not `\\`, so an arbitrary line-broken environment is left alone.
    ("align_user_env_ampersand", WrapMode::Preserve, 80),
    ("align_user_env_uneven", WrapMode::Preserve, 80),
    ("align_user_env_linebreak_only", WrapMode::Preserve, 80),
    ("align_columns_uneven_rows", WrapMode::Preserve, 80),
    ("align_columns_linebreak_optional", WrapMode::Preserve, 80),
    ("align_row_terminators", WrapMode::Preserve, 80),
    ("align_continuation_join", WrapMode::Preserve, 80),
    ("pmatrix_columns", WrapMode::Preserve, 80),
    ("align_nested_block_cell", WrapMode::Preserve, 80),
    ("align_nested_aligned_cell", WrapMode::Preserve, 80),
    // The block-cell layout recurses (a grid inside a grid inside a grid) and
    // survives a wrapper around the nested environment (`\left...\right`, a group):
    // the hang anchors at the first node of the cell that cannot stay flat, and
    // the wrapper's own body alignment keeps the nested `\end{...}` under its
    // `\begin{...}` (one column inside the opening delimiter).
    ("align_nested_recursive", WrapMode::Preserve, 80),
    ("align_nested_left_right_cell", WrapMode::Preserve, 80),
    (
        "align_nested_block_mid_row_fallback",
        WrapMode::Preserve,
        80,
    ),
    ("align_blank_line_in_cell_fallback", WrapMode::Preserve, 80),
    // Comments and rule lines in an alignment grid: a comment-only line is kept as
    // a passthrough between rows (not counted toward column widths); an end-of-line
    // comment trails its row after the `\\`; a mid-row comment (more cells follow)
    // would comment them out, so it falls back to the plain indented body. With the
    // table environments now flagged `align`, `tabular`/`array` grid-align their
    // cells with `\hline`/booktabs rules preserved as passthrough lines.
    ("align_comment_only_line", WrapMode::Preserve, 80),
    ("align_trailing_comment", WrapMode::Preserve, 80),
    ("align_comment_mid_row_fallback", WrapMode::Preserve, 80),
    // A final row whose trailing comment is followed by comment-only lines keeps
    // the grid: the first comment trails the row, the rest are passthrough lines.
    // Falling back instead diverged across passes under `Reflow` - the fallback
    // merged the comment lines into one, which the *second* pass then laid out as
    // a grid, spacing the `&` (issue #54, HoTT/book `equivalences.tex`).
    ("align_trailing_comment_lines", WrapMode::Reflow, 80),
    ("tabular_hline", WrapMode::Preserve, 80),
    ("tabular_booktabs", WrapMode::Preserve, 80),
    // A comment-only line directly above a rule command binds into it as a
    // `DOC_COMMENT` (issue #49): the passthrough then spans physical lines,
    // each of which keeps the grid indent.
    ("tabular_rule_doc_comment", WrapMode::Preserve, 80),
    // A rule command (`\toprule`) on its own line whose next line opens with a
    // braced cell (`{Scenario}`): the greedy parser glues the `{...}` onto the rule
    // as a bogus argument, but arity refinement peels it back so the rule stays a
    // passthrough line and the cell rejoins its row and grid-aligns.
    ("align_rule_overattached_cell", WrapMode::Preserve, 80),
    ("array_columns", WrapMode::Preserve, 80),
    // Column-spec-aware L/C/R alignment: cells align per the `{lcr}` spec, a
    // right-aligned numeric column pads on the left (no trailing whitespace), a
    // `\multicolumn` spans its columns, `p{...}` reads as left, `\cmidrule(lr){2-3}`
    // and same-line `\\ \hline` stay passthrough lines, and an unknown spec falls
    // back to all-left.
    ("tabular_align_lcr", WrapMode::Preserve, 80),
    ("tabular_align_right_numeric", WrapMode::Preserve, 80),
    ("tabular_multicolumn", WrapMode::Preserve, 80),
    ("issue_215_xltabular_caption", WrapMode::Sentence, 80),
    ("tabular_cmidrule_trim", WrapMode::Preserve, 80),
    ("tabular_rule_same_line", WrapMode::Preserve, 80),
    ("tabular_pmb_left", WrapMode::Preserve, 80),
    ("tabular_unknown_spec_fallback", WrapMode::Preserve, 80),
    // Named math environments parse in math mode (their body is a `MATH` node), so
    // they format math-aware like `\[...\]`: a single-formula `equation` breaks at its
    // top-level relations (the relation column aligns the continuation lines); a
    // `gather` stacks its `\\` rows; an `align` grid lays its `&` columns with
    // role-aware cell spacing (`x&=a+b` normalizes to `x & = a + b`).
    ("math_env_equation", WrapMode::Preserve, 80),
    // A leading brace group separated from `\begin{equation}` is greedy BEGIN
    // tail content, not a header argument. The specialized math lowering must
    // retain it alongside the following `MATH` node (issue #120).
    ("math_env_begin_tail", WrapMode::Preserve, 80),
    // A comment-bearing leading group is likewise greedy BEGIN tail content. If
    // a following `&` makes the grid decline, the fallback must still lower that
    // group in math mode, preserving its operator context and one-column hang.
    ("math_grid_begin_tail_comment", WrapMode::Reflow, 80),
    ("math_env_gather", WrapMode::Preserve, 80),
    ("math_env_gathered", WrapMode::Reflow, 80),
    // `empheq` selects an AMS display environment through its mandatory keyval
    // argument, but its collected body is always math. Preserve-mode formatting
    // still normalizes relation and binary-operator spacing inside its grid
    // (issue #172).
    ("issue_172_empheq_math", WrapMode::Preserve, 80),
    ("math_env_align_spacing", WrapMode::Preserve, 80),
    // expl3 code formatting in a `.tex` document. A `~` is the catcode-10 literal
    // space and breaks like an ordinary (breakable) space when a line overflows,
    // staying at the line end. An inline `\ExplSyntaxOn ... \ExplSyntaxOff` island
    // amid running prose is split out and laid out as code, the surrounding prose
    // still reflowing.
    ("reflow_expl_tilde_breaks", WrapMode::Reflow, 40),
    ("reflow_expl_straddle", WrapMode::Reflow, 80),
    // Sentence wrap (`WrapMode::Sentence`): one sentence per line, line width
    // ignored. Boundary detection is the English abbreviation profile
    // (`formatter::sentence`): a `.`/`!`/`?` ends a sentence unless the word is a
    // known abbreviation (`e.g.`, `Dr.`, `Fig.~`), an ellipsis (`...`/`...`), or a
    // contextual abbreviation whose following word signals the sentence continues
    // (`U.S. Government` stays; `u.s. However` splits). Inline math ending in `.`
    // (`$x$.`) breaks; a `.` *inside* math (`$a.b$`) does not. `sentence` reaches
    // every prose context reflow does - list items keep their hanging indent, a
    // `\caption{...}` prose argument sentence-wraps inside its block. Width is
    // ignored even at width 20 (`sentence_long_no_width_break`).
    ("sentence_basic", WrapMode::Sentence, 80),
    ("sentence_abbreviations", WrapMode::Sentence, 80),
    ("sentence_ellipsis", WrapMode::Sentence, 80),
    ("sentence_contextual_abbrev", WrapMode::Sentence, 80),
    ("sentence_inline_math", WrapMode::Sentence, 80),
    ("sentence_list_items", WrapMode::Sentence, 80),
    ("sentence_caption", WrapMode::Sentence, 80),
    ("sentence_long_no_width_break", WrapMode::Sentence, 20),
    ("issue_188_inline_prose_in_group", WrapMode::Sentence, 80),
    // Issue #163: postpositive citations belong to the preceding sentence, even
    // across an authored break; textual citations begin the next sentence. Plain
    // `\cite` is source-directed because its behavior depends on the citation
    // system: it attaches on the same line and preserves an authored break.
    ("issue_163_sentence_citations", WrapMode::Sentence, 80),
    // Semantic wrap (`WrapMode::Semantic`, sembr): the sentence breaks above *plus*
    // preserving the author's own soft line breaks. An authored break after a comma
    // clause survives (`semantic_preserve_authored_break`), and a run-on sentence on
    // one source line is still sentence-split (`semantic_adds_sentence_break`).
    ("semantic_preserve_authored_break", WrapMode::Semantic, 80),
    ("semantic_adds_sentence_break", WrapMode::Semantic, 80),
    // An expl3 conditional in a `.tex` document body, whose `N` slot is the relation
    // `=` (issue #106). The relation is a `WORD` sibling, so greedy attachment never
    // reaches the branch groups and they sit at the *stream* level rather than on the
    // command - the sibling-attached shape.
    ("expl_relation_slot_statement", WrapMode::Reflow, 80),
];

fn fixture_path(name: &str, file: &str) -> PathBuf {
    fixture_root().join(name).join(file)
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/formatter")
}

#[test]
fn every_formatter_fixture_is_registered_once() {
    let mut registered: BTreeMap<&'static str, &'static str> = BTreeMap::new();
    let mut register = |name, family| {
        if let Some(previous) = registered.insert(name, family) {
            panic!("fixture {name} is registered in both {previous} and {family}");
        }
    };

    for &(name, _, _) in FIXTURES {
        register(name, "FIXTURES");
    }
    for &(name, _) in PACKAGE_FIXTURES {
        register(name, "PACKAGE_FIXTURES");
    }
    for &name in DTX_FIXTURES {
        register(name, "DTX_FIXTURES");
    }
    for &(name, _, _) in DTX_REFLOW_FIXTURES {
        register(name, "DTX_REFLOW_FIXTURES");
    }
    for &name in INS_FIXTURES {
        register(name, "INS_FIXTURES");
    }
    for &(name, _, _, _) in MATH_WRAP_FIXTURES {
        register(name, "MATH_WRAP_FIXTURES");
    }

    let mut on_disk = BTreeSet::new();
    for entry in fs::read_dir(fixture_root()).expect("read formatter fixture directory") {
        let entry = entry.expect("read formatter fixture entry");
        assert!(
            entry.file_type().expect("read fixture entry type").is_dir(),
            "unexpected non-directory in formatter fixtures: {}",
            entry.path().display()
        );
        // Skip empty directories, which Git cannot track.
        if fs::read_dir(entry.path())
            .expect("read formatter fixture")
            .next()
            .is_none()
        {
            continue;
        }
        on_disk.insert(
            entry
                .file_name()
                .into_string()
                .expect("formatter fixture name must be UTF-8"),
        );
    }

    for name in registered.keys() {
        assert!(
            on_disk.contains(*name),
            "registered formatter fixture {name} does not exist on disk"
        );
    }
    for name in &on_disk {
        assert!(
            registered.contains_key(name.as_str()),
            "formatter fixture {name} is not registered"
        );
    }
}

/// Package/class fixtures under `tests/fixtures/formatter/<name>/`, each an
/// `input.<ext>` + `expected.<ext>` pair where `<ext>` is `sty` or `cls`. They are
/// parsed and formatted under the [`LatexFlavor::Package`] flavor (`@` is a letter
/// throughout, the implicit `\makeatletter`) and under [`WrapMode::Reflow`],
/// exactly as the CLI/LSP resolve a `.sty`/`.cls` file - every file kind reflows
/// unless the caller overrides `wrap`. Package code barely reaches the prose fill:
/// expl3 regions own their own layout regardless of wrap mode, and a command-only
/// physical line keeps its own line (`line_is_command_only`).
const PACKAGE_FIXTURES: &[(&str, &str)] = &[
    ("package_at_letter_command", "sty"),
    ("class_provides_preserve", "cls"),
    // A trailing comment on the explicit region-ending `\ExplSyntaxOff` remains
    // on that line instead of binding forward into the following definition.
    ("issue_132_expl_off_comment_definition", "sty"),
    // A glued keyval comma and the newline emitted when it breaks must both
    // normalize to the same empty-flat/broken-newline separator. Otherwise the
    // two passes can disagree about whether the bracket fits (issue #121).
    ("issue_121_keyval_glued_fixed_point", "sty"),
    // expl3 code formatting, which the wrap mode never reaches:
    // inside an expl3 region (catcode-9 whitespace / catcode-10 `~`) the formatter
    // owns layout regardless of wrap mode - messy indentation is normalized, a
    // function body becomes an indented block, short brace arguments stay inline
    // (`{ value }`), and parameter runs glue tight (`{#1}`, `#1#2`).
    ("expl_function_def", "sty"),
    ("expl_inline_vs_block_groups", "sty"),
    // Use the expl3 style guide's conditional example to verify that each
    // leading conditional branch gets its own line regardless of width.
    ("expl_conditional_gold", "sty"),
    // A one-sided (`:nT`) conditional explodes its single branch onto its own line
    // too - the trailing `T`/`F` run is the branch count, so `:nT`/`:nF` is one
    // branch.
    ("expl_conditional_oneside", "sty"),
    // A comment among the branches does not cost the exploded shape (issue #101):
    // one trailing a branch rides that branch's line, an own-line one keeps its own
    // line between branches, and a comment after the whole call (not a child of the
    // command) leaves a fitting conditional flat.
    ("expl_conditional_annotated_branches", "sty"),
    // Issue #101 in full: an annotated branch beside a multi-line one. Each brace
    // argument breaks on its own body - `{ > }` and `{ 1 }` stay inline rather than
    // detonating in sympathy with the sibling the comment forced open.
    ("expl_conditional_comment_siblings", "sty"),
    // The explosion does not depend on where greedy attachment put the branches. A
    // single-token (`N`/`V`) slot breaks attachment, so the branch groups end up on a
    // later sibling - all three peeled off `\l_mypkg_seq`, two off `\l_tmpa_tl`, or at
    // the stream level once a `WORD` relation intervenes - and every one of these fits
    // 80 columns, so the width path would have collapsed it onto one line. Resolved
    // from the call unit's `T`/`F` slots (`expl3_unit`), not from the head node's
    // children, so all four shapes here lay out identically.
    ("expl_conditional_sibling_branches", "sty"),
    // The *mid-line* mirror, pinning that the unit rescan stays out of it. A
    // conditional consumed as another call's `N` slot is a token being passed, not a
    // call: `{ undef }` is `\mypkg_patch:NNnn`'s third argument, so resolving a unit
    // headed at `\cs_if_exist:NTF` would claim it as a true branch and explode the
    // outer call's arguments. Neither line may move - the trailing arm reads only the
    // conditional node's own greedily attached children, which is empty here.
    ("expl_conditional_sibling_trailing", "sty"),
    // A recognized conditional renders all-or-nothing even inside a *fallback*
    // statement, where both position-keyed paths are gated off: a fitting call stays
    // flat, an overflowing one explodes wholly rather than hanging only its last
    // branch and splitting the branch list across two indents.
    ("expl_conditional_in_fallback", "sty"),
    // An expl3 call adds a leading argument space without affecting the
    // tight parameter group `{#1}`. An embedded LaTeX2e command keeps its gap.
    ("expl_arg_leading_space", "sty"),
    // The l3styleguide's *simple run of parameter* exception: `{#1}`, `{#1#2}`,
    // `{##1}` stay tight (and a padded `{ #1 }` normalizes to tight), while a
    // multi-parameter group with interior spaces (`{ #1 #2 }`) or any
    // non-parameter token (`{ X #2 }`) keeps the canonical inner spaces - exactly
    // the discrimination the guide's own worked example draws.
    ("expl_param_run_tight", "sty"),
    // The positional gate (issue #69): a `\ProvidesExplPackage` in `\def`-definee
    // position (`\protected\def\ProvidesExplPackage`) is tokenized, never executed,
    // so it opens no formatter-owned region - the loader body is left to generic
    // layout, not relaid as expl3 code (which would rewrite real space tokens).
    ("expl_region_midline_open", "sty"),
    // The positional gate, stored-toggle case (issue #69): an `\ExplSyntaxOn` stored
    // inside a definition body is never executed at load, so it opens no region; the
    // following top-level code with `{ x }`/`[ y ]` shapes is left untouched.
    ("expl_region_false_positive", "sty"),
    // Comments in expl3 code: a *trailing* comment rides its statement line
    // zero-width (rustfmt-style - the line may overflow, but prose length
    // never re-breaks code and the comment is never relocated), and an
    // *own-line* comment that binds leading into the next command
    // renders as comment lines continuing the statement -
    // never an opaque block, which would strand a blank line and split the
    // statement head (issue #61, l3bigint.dtx).
    ("expl_doc_comment_statement", "sty"),
    // Structural statement boundaries: a call unit is the head plus the
    // arguments its argspec arity consumes, so authored mid-call newlines join -
    // `\tl_set:Nn` gathers its two arguments across lines, and an `Npn`/`Nn`
    // definition (parameter text shape-scanned, over-attached body peeled back)
    // is one statement regardless of where its body group was authored.
    ("expl_stmt_join", "sty"),
    // The mirror: statement boundaries are formatter-owned, so several complete
    // calls authored on one line split to one call per line.
    ("expl_stmt_split", "sty"),
    // Fallback interleaving: a `w`-spec head (`\exp_after:wN`) and a colonless
    // 2e head (`\def`) have no derivable arity, so their authored physical lines
    // stay the statements - a recognized call sharing the `\def` line is *not*
    // split out - while the recognized `\tl_set:Nn` between them is structural.
    ("expl_stmt_fallback_mixed", "sty"),
    // A blank line (preserved separator) ends a call unit mid-consumption: the
    // partial `\tl_set:Nn \l_demo_tl` commits as-is before the blank, and the
    // stranded `{ x }` starts a fresh statement-leading hang after it.
    ("expl_stmt_blank_end", "sty"),
    // Measure the short leading arguments without charging them for the
    // wrapped body of the last group (issue #71, `latex-lab-block.dtx`).
    ("expl_trailing_block_hug", "sty"),
    // Break before an overflowing trailing conditional so it starts a statement
    // on reparse (issue #96, `lthooks.dtx`).
    ("expl_conditional_trailing", "sty"),
    // An empty false branch must stay separate from the closing brace of
    // a multiline true branch (issue #94, siunitx). The true branch has
    // one statement that breaks on width, so it only acquires a structural
    // break after reparse.
    ("expl_trailing_empty_branch", "sty"),
    // A trailing group with several commands can acquire a statement break
    // after wrapping. Choose the brace layout from width so both passes agree
    // (`tagpdf.sty`, `latex-lab-testphase-bookmark.sty`).
    ("expl_trailing_hang_group", "sty"),
    // The leading comment forces the enclosing block open. Its body must
    // render in break mode so the wrapped inner group keeps the same layout
    // on reparse (issue #97, `l3auxdata.dtx`).
    ("expl_forced_block_body_mode", "sty"),
    // A fallback group that wraps can become a forced-break group on
    // reparse. The trailing sibling's gap must survive that change.
    // The backend list must exceed the width and have a following group
    // to exercise this case (`expl3.sty`).
    ("expl_fallback_forced_group_sibling", "sty"),
    // Keep the required space before the recognized sibling command in a
    // fallback statement (`lipsum.sty`). The earlier call must fail argspec
    // matching, and the multiline brace group must be its sibling.
    // The following `\tl_put_right:NV` may overflow because the gap between
    // its single-token arguments is unbreakable.
    ("expl_fallback_forced_group_glue", "sty"),
    // A hugging fill keeps the forced group's opening beside the fallback
    // head. This fixture relies on `\hbox_set_to_wd:Nnn` failing to consume
    // `\l_shipout_box_wd_dim` as an `n` argument (`ltshipout.dtx`).
    ("expl_fallback_hug_head", "sty"),
    // The wrap inside `\@latex@error` must leave the following `\@ehc`
    // glued to the closing brace (`latex-lab-block.dtx`).
    ("expl_fallback_abutting_sibling", "sty"),
    // In-region `BracketPolicy` audit: bracket re-attachment is
    // stable across passes because the formatter never creates or removes a
    // *flush* junction before a `[` - flush-ness before an attached bracket is
    // a preserved predicate, and space<->lone-newline conversion is invisible
    // to every bracket gate. Four load-bearing shapes: a spaced attached `[...]`
    // that overflows (the fill breaks before the `[`; greedy attachment
    // crosses the newline and re-forms the same unit), a flush `[x]` on an
    // expl3-named head (kept flush - the l3 leading-space respace does not
    // apply to an `OPTIONAL`), the issue-#55 nested shape (the outer `[` stays
    // a plain token only while the flush inner `[` claims the lone `]` in the
    // reachability scan - the inner junction must stay flush), and a bare
    // unattached `[` (its authored gap stands).
    ("expl_bracket_attachment", "sty"),
];

#[test]
fn package_fixtures_match_expected() {
    for &(name, ext) in PACKAGE_FIXTURES {
        let style = FormatStyle::default().with_wrap(WrapMode::Reflow);
        let input = fs::read_to_string(fixture_path(name, &format!("input.{ext}")))
            .unwrap_or_else(|e| panic!("read {name}/input.{ext}: {e}"));
        let expected = fs::read_to_string(fixture_path(name, &format!("expected.{ext}")))
            .unwrap_or_else(|e| panic!("read {name}/expected.{ext}: {e}"));

        // Under the package flavor the input must parse cleanly (in particular, no
        // spurious diagnostics from `@`-bearing control words mis-lexing).
        assert!(
            parse_with_flavor(&input, LatexFlavor::Package)
                .errors()
                .is_empty(),
            "fixture {name} input must parse cleanly under the package flavor"
        );

        let formatted = format_with_style_flavored(&input, style, LatexFlavor::Package)
            .unwrap_or_else(|e| panic!("format {name}: {e}"));
        assert_eq!(formatted, expected, "fixture {name} output mismatch");

        if let Err(msg) = check_format_invariants(&input, style, LatexFlavor::Package.into()) {
            panic!("fixture {name}: {msg}");
        }
    }
}

/// `.dtx` (docstrip) fixtures under `tests/fixtures/formatter/<name>/`, each an
/// `input.dtx` + `expected.dtx` pair. They are parsed and formatted under the
/// docstrip [`LexConfig`] (`dtx: true`, `Document` flavor) and under
/// [`WrapMode::Reflow`], exactly as the CLI/LSP resolve a `.dtx` file. Reflow is
/// safe here because the formatter declines it wherever the `%` margin would be
/// escaped (see `lower_dtx_doc_paragraph`), in every wrap mode. The
/// two-layer rules are pinned here: documentation margins (`%`) and docstrip
/// guards (`%<...>`) stay byte-for-byte at column 0, a `macrocode` body formats as
/// code at a column-0 base, and a documentation-layer environment's frames are
/// never reindented or split.
const DTX_FIXTURES: &[&str] = &[
    "dtx_macrocode_basic",
    "dtx_macrocode_nested_groups",
    "dtx_prose_itemize",
    "dtx_guards",
    "dtx_driver",
    "dtx_margin_blank_line",
    // A virtual documentation region owns its leading `%`; generic trivia
    // consumption must not retain it and let the region wrapper add a second one.
    "issue_125_dtx_empty_documentation",
    // The mathtools smoke-test reproducer: command-only doc lines must remain a
    // fixed point after their `%  ` margins normalize (issue #126).
    "issue_126_dtx_command_lines",
    // A section and its glued label normalize onto adjacent documentation lines.
    // The label remains part of the heading unit, so the blank separator belongs
    // after the label rather than between the two commands (issue #166).
    "issue_166_dtx_section_label",
    // A virtual environment at the start of a doc paragraph owns the floated
    // leading margin even when ordinary prose follows it in the same paragraph.
    "issue_126_dtx_environment_then_prose",
    // Inline math in a virtual doc environment must treat physical margins as
    // framing; a literal `%` would comment out the rest of the formula.
    "issue_126_dtx_inline_math_margin",
    // Every docstrip guard owns its physical line. Reflow must not join adjacent
    // guarded commands and turn the later guard into a `%` comment.
    "issue_132_dtx_adjacent_guards",
    // Physical margins inside a virtual documentation environment are framing,
    // including at an optional argument's closing edge.
    "issue_132_dtx_optional_argument",
    // A prose-layer tabular environment must choose the same generic/grid path
    // before and after its physical documentation margins are normalized.
    "issue_132_dtx_tabular",
    // A documentation-layer environment whose `\begin` shares its line with
    // body content is not a frame. Splitting after the header would move that
    // content off the `%` margin (smoke-test issue #127, mathtools).
    "issue_127_dtx_inline_environment_body",
    // A math grid inside virtual `.dtx` documentation owns physical `%` margins
    // only as framing. They must not survive as grid-cell text and become a
    // second `%` that comments out each row (smoke-test issue #138, xcolor).
    "issue_138_dtx_doc_math_grid",
    "dtx_expl3_chunks",
    // A leading expl3 conditional in `macrocode` uses the same branch
    // layout as the package fixture `expl_conditional_gold`.
    "dtx_expl3_conditional",
    // An unmargined doc-part line (a stray `␣%` between chunks, issue #58) is
    // still documentation: an open expl3 region owns only `macrocode` bodies,
    // so the following `% \subsection` keeps its column-0 margin.
    "dtx_expl3_unmargined_doc_line",
    // Doc-prose display math (`% \[...\]`) holding a matrix/array: the nested
    // environment must keep its `%` margins verbatim rather than being re-broken
    // off column 0 (issue #61, l3backend-draw.dtx / l3color.dtx). Covers both a
    // margin-framed `bmatrix` and a `\left\{\begin{array}` opened mid-line.
    "dtx_doc_margin_math",
    // An expl3 code group whose body carries a docstrip guard (`%<...>`) or margin
    // must never flatten inline (issue #61, l3ldb.dtx): a guard off line-start
    // re-lexes as an ordinary `%` comment that swallows the closing brace,
    // unbalancing the enclosing group on the next parse. Forcing the broken form
    // keeps the guard column-0 pinned and the layout a fixed point.
    "dtx_expl3_guarded_group",
    // Docstrip guards *between the arguments* of an expl3 command (issue #78,
    // l3backend-basics.dtx's per-backend `.def` list). The command lays out its
    // attached arguments as a width fill (`Statements::Ignore`, source newlines
    // collapsed), so without pinning the guard would pack onto the previous line
    // as a trailing `%<...>` comment - losing its docstrip meaning and re-lexing on
    // the next pass as a comment that swallows the following `{...}` (a shape drift
    // that never reaches a fixed point). Each guard must open its own line at
    // column 0, its guarded argument following on the same line.
    "dtx_expl3_guarded_arguments",
    // A *fully*-guarded expl3 chunk (a docstrip release block, every line led by
    // `%<latexrelease>`) is preserved verbatim, not block-relaid (issue #72,
    // latex2e `ltcmdhooks.dtx`): the guards pin every line to column 0, so
    // reflowing would strand a delimiter or wrapped token onto an unguarded line
    // - a docstrip meaning change that also never reaches a fixed point. The
    // surrounding *unguarded* expl3 code still formats (its `\cs_new` body
    // collapses and gains l3 brace spacing), proving the region subtraction is
    // surgical.
    "dtx_expl3_guarded_release_block",
    // Adjacent release blocks where a fully guarded expl3 definition has a
    // multi-line parameter text. The parser attaches the continuation guards
    // inside the command, while the trailing single-line commands keep their
    // guards as paragraph siblings. Both shapes must remain byte-faithful.
    "dtx_expl3_adjacent_release_blocks",
    // An *indented* `macrocode` begin frame (smoke-test issue #71, multicol.dtx /
    // latex-lab-block.dtx): `\DocInput` runs the documentation part under
    // `\MakePercentIgnore`, so a `%` there is catcode 9 at any column and the
    // frame opens a chunk exactly like the column-0 spelling. The formatter owns
    // the margin, so it re-pins the frame at column 0 - a trivia-only change.
    // An indented closer (issue #250) keeps the spaces before its delimiter,
    // which doc.sty captures as part of the code listing.
    "dtx_indented_macrocode_frame",
    // A fallback line's hugging fill and the *early line commits* that take its
    // atoms away from `commit_line` must build the same fill: the trailing
    // command arm hands a head off as one fill, and if that head were a plain
    // [`Ir::Fill`] the very atoms that hugged mid-line would break instead
    // (latex3's `xo-place.dtx`). Load-bearing: the `\int_compare:nNnT` line must
    // be fallback (the `nNnT` shape does not consume `\c_one`), its
    // greedily-attached `{...}` must detonate on a *guard* rather than width, and
    // the statement must end in a trailing command carrying a block
    // (`\bool_if:NT \g_xor_trial_failed_bool {...}`) - that is the arm that
    // commits early. The mid-chunk `\cs_new_nopar:Npn ... {` left open across the
    // prose is the file's own shape, and what puts the closing `}` at the end.
    "dtx_expl3_fallback_head_fill",
];

/// The docstrip config a `.dtx` file resolves to (`FileKind::Dtx`).
fn dtx_config() -> LexConfig {
    LexConfig::from(LatexFlavor::Document).with_dtx(true)
}

#[test]
fn dtx_fixtures_match_expected() {
    for &name in DTX_FIXTURES {
        let style = FormatStyle::default().with_wrap(WrapMode::Reflow);
        let input = fs::read_to_string(fixture_path(name, "input.dtx"))
            .unwrap_or_else(|e| panic!("read {name}/input.dtx: {e}"));
        let expected = fs::read_to_string(fixture_path(name, "expected.dtx"))
            .unwrap_or_else(|e| panic!("read {name}/expected.dtx: {e}"));

        // Under the docstrip config the input must parse cleanly.
        assert!(
            parse_with_flavor(&input, dtx_config()).errors().is_empty(),
            "fixture {name} input must parse cleanly under the dtx config"
        );

        let formatted = format_with_style_flavored(&input, style, dtx_config())
            .unwrap_or_else(|e| panic!("format {name}: {e}"));
        assert_eq!(formatted, expected, "fixture {name} output mismatch");

        assert_eq!(
            perturb::nontrivia_content(&formatted, dtx_config()),
            perturb::nontrivia_content(&format!("{input}\n"), dtx_config()),
            "fixture {name} changed non-trivia content"
        );
        assert_eq!(
            comment_texts(&formatted, dtx_config()),
            comment_texts(&input, dtx_config()),
            "fixture {name} changed protected comments"
        );

        // Idempotent (same config + style), clean, and lossless.
        assert_eq!(
            format_with_style_flavored(&formatted, style, dtx_config()).expect("reformat"),
            formatted,
            "fixture {name} is not idempotent"
        );
        let reparsed = parse_with_flavor(&formatted, dtx_config());
        assert!(
            reparsed.errors().is_empty(),
            "fixture {name} formatted output must parse cleanly"
        );
        assert_eq!(
            reparsed.syntax().to_string(),
            formatted,
            "fixture {name} formatted output must round-trip losslessly"
        );
    }
}

#[test]
fn dtx_document_environment_is_structural_in_every_wrap_mode() {
    let input = fs::read_to_string(fixture_path(
        "issue_127_dtx_inline_environment_body",
        "input.dtx",
    ))
    .expect("read issue #127 input");
    for wrap in [
        WrapMode::Reflow,
        WrapMode::Stable,
        WrapMode::Sentence,
        WrapMode::Semantic,
        WrapMode::Preserve,
    ] {
        let style = FormatStyle::default().with_wrap(wrap);
        let formatted = format_with_style_flavored(&input, style, dtx_config()).expect("format");
        assert!(
            formatted.contains("%   \\begin{picture}(90,30)(-30,40)"),
            "picture header split under {wrap:?}:\n{formatted}"
        );
        assert!(
            formatted.lines().all(|line| line.starts_with('%')),
            "documentation line lost its margin under {wrap:?}:\n{formatted}"
        );
        assert_eq!(
            format_with_style_flavored(&formatted, style, dtx_config()).expect("reformat"),
            formatted,
            "document environment is not idempotent under {wrap:?}"
        );
    }
}

/// Whether every line of a `.dtx` reflow fixture's output has to fit the width.
///
/// The width guarantee covers what the formatter *lays out*; a construct it
/// declines to break on a structural gate is out of its scope and legitimately
/// overflows. Opting out is per fixture and has to name the gate, so a new
/// overflow cannot appear silently.
#[derive(Clone, Copy)]
enum WidthBound {
    /// Every output line fits `line_width`.
    Enforced,
    /// The fixture pins a line the formatter deliberately leaves over-width.
    DeclinedBreak,
}

/// `.dtx` reflow fixtures: `(name, line_width, width_bound)`. The same mode as
/// [`DTX_FIXTURES`] under the same docstrip [`LexConfig`], but at a narrow width,
/// so the documentation *prose* layer rewraps while a canonical `% ` margin
/// is re-emitted on every wrapped line. Structured content (margin-framed lists,
/// `macrocode` frames) and the `%`-only paragraph separator must round-trip
/// byte-for-byte; only running prose reflows.
const DTX_REFLOW_FIXTURES: &[(&str, usize, WidthBound)] = &[
    // A single long doc line wrapped onto several `% ` lines.
    ("dtx_reflow_prose_wrap", 50, WidthBound::Enforced),
    // Short lines join; a `%no-space` margin normalizes to `% `.
    ("dtx_reflow_prose_joins", 80, WidthBound::Enforced),
    // The `%`-only separator round-trips; the two paragraphs rewrap independently
    // (the second one's leading margin floats out of its paragraph).
    ("dtx_reflow_margin_blank_line", 80, WidthBound::Enforced),
    // A margin-framed `itemize` stays byte-identical (no item-line reflow).
    ("dtx_reflow_itemize", 50, WidthBound::Enforced),
    // A `\title{^^A...}` block whose argument carries `%` margins, and a guarded
    // `%<package>` line, both stay byte-identical - the block through the raw
    // margined-block path, the guard through its column-0 line segment - while
    // the plain prose paragraph between them still rewraps.
    ("dtx_reflow_margin_escape", 50, WidthBound::Enforced),
    // A margin-framed `\changes{...}` block amid long prose: the prose on both
    // sides rewraps under `% `, the block's interior lines stay byte-identical,
    // and its non-canonical `%   ` first-line margin normalizes to `% `.
    ("dtx_reflow_block_amid_prose", 50, WidthBound::Enforced),
    // A `%<package>` guard line inside a doc paragraph: the guard line keeps its
    // column-0 pin byte-identically while the prose on both sides rewraps.
    ("dtx_reflow_guard_mid_paragraph", 50, WidthBound::Enforced),
    // The residual margin-escape gate: a forced-break block with an *unmargined*
    // interior line cannot ride the `% ` margin, so the whole paragraph stays
    // byte-identical on the preserve path.
    ("dtx_reflow_block_escape_residual", 50, WidthBound::Enforced),
    // A glued macro-like documentation atom has no safe or useful prose break.
    // Keep it intact-even over width-instead of splitting a nested `\textit`
    // argument and synthesizing margins that change pass 2's lowering.
    ("issue_128_dtx_nested_group", 80, WidthBound::DeclinedBreak),
    // A root-level paragraph sharing doc prose with two `macrocode` chunks
    // (an out-of-region expl3 run): the prose rewraps under `% ` while each
    // chunk commits raw behind its byte-exact `%    ` frame lead.
    ("dtx_reflow_expl3_doc_run", 50, WidthBound::Enforced),
    // Fully margin-owned virtual environments compose with prose on either side;
    // each environment owns its generated margins while the surrounding prose
    // resumes the ordinary `DtxProse` fill.
    ("dtx_reflow_virtual_regions", 50, WidthBound::Enforced),
    // A `function` environment's xparse `v` name argument is a same-line VERB
    // capture, so its preceding optional must not break. The ordinary `axis`
    // optional can expand with synthesized doc margins, and `\documentclass`
    // inside the `%<*driver>` region expands as ordinary code.
    (
        "dtx_reflow_optional_on_doc_line",
        50,
        WidthBound::DeclinedBreak,
    ),
];

#[test]
fn dtx_reflow_fixtures_match_expected() {
    for &(name, line_width, width_bound) in DTX_REFLOW_FIXTURES {
        let style = FormatStyle::default()
            .with_wrap(WrapMode::Reflow)
            .with_line_width(line_width);
        let input = fs::read_to_string(fixture_path(name, "input.dtx"))
            .unwrap_or_else(|e| panic!("read {name}/input.dtx: {e}"));
        let expected = fs::read_to_string(fixture_path(name, "expected.dtx"))
            .unwrap_or_else(|e| panic!("read {name}/expected.dtx: {e}"));

        // Under the docstrip config the input must parse cleanly.
        assert!(
            parse_with_flavor(&input, dtx_config()).errors().is_empty(),
            "fixture {name} input must parse cleanly under the dtx config"
        );

        let formatted = format_with_style_flavored(&input, style, dtx_config())
            .unwrap_or_else(|e| panic!("format {name}: {e}"));
        assert_eq!(formatted, expected, "fixture {name} output mismatch");
        check_format_invariants_with(&input, dtx_config(), |text| {
            format_with_style_flavored(text, style, dtx_config())
        })
        .unwrap_or_else(|error| panic!("fixture {name} broke an invariant: {error}"));

        // No reflowed line exceeds the width (a fill never overflows except an
        // unbreakable atom wider than the line, which these fixtures avoid) -
        // unless the fixture exists to pin a break the formatter declines.
        if let WidthBound::Enforced = width_bound {
            for line in formatted.lines() {
                assert!(
                    line.chars().count() <= line_width,
                    "fixture {name} line exceeds width {line_width}: {line:?}"
                );
            }
        }

        // Idempotent (same config + style), clean, and lossless.
        assert_eq!(
            format_with_style_flavored(&formatted, style, dtx_config()).expect("reformat"),
            formatted,
            "fixture {name} is not idempotent"
        );
        let reparsed = parse_with_flavor(&formatted, dtx_config());
        assert!(
            reparsed.errors().is_empty(),
            "fixture {name} formatted output must parse cleanly"
        );
        assert_eq!(
            reparsed.syntax().to_string(),
            formatted,
            "fixture {name} formatted output must round-trip losslessly"
        );
    }
}

/// `.ins` (docstrip installation script) fixtures under
/// `tests/fixtures/formatter/<name>/`, each an `input.ins` + `expected.ins` pair.
/// A `.ins` is a driver TeX runs directly, so - unlike a `.dtx` - it is parsed as
/// plain `Document`-flavored LaTeX with the docstrip mode *off* (`dtx: false`):
/// a leading `%` stays an ordinary comment (never a `DOC_MARGIN`), so commented-out
/// driver lines are protected. It defaults to [`WrapMode::Preserve`] (it is code),
/// exactly as the CLI/LSP resolve a `.ins` file (`FileKind::Ins`).
const INS_FIXTURES: &[&str] = &["ins_driver"];

/// The config a `.ins` file resolves to (`FileKind::Ins`): plain `Document`
/// flavor, no docstrip mode.
fn ins_config() -> LexConfig {
    LexConfig::from(LatexFlavor::Document)
}

#[test]
fn ins_fixtures_match_expected() {
    for &name in INS_FIXTURES {
        let style = FormatStyle::default().with_wrap(WrapMode::Reflow);
        let input = fs::read_to_string(fixture_path(name, "input.ins"))
            .unwrap_or_else(|e| panic!("read {name}/input.ins: {e}"));
        let expected = fs::read_to_string(fixture_path(name, "expected.ins"))
            .unwrap_or_else(|e| panic!("read {name}/expected.ins: {e}"));

        assert!(
            parse_with_flavor(&input, ins_config()).errors().is_empty(),
            "fixture {name} input must parse cleanly under the ins config"
        );

        let formatted = format_with_style_flavored(&input, style, ins_config())
            .unwrap_or_else(|e| panic!("format {name}: {e}"));
        assert_eq!(formatted, expected, "fixture {name} output mismatch");

        // Idempotent (same config + style), clean, and lossless.
        assert_eq!(
            format_with_style_flavored(&formatted, style, ins_config()).expect("reformat"),
            formatted,
            "fixture {name} is not idempotent"
        );
        let reparsed = parse_with_flavor(&formatted, ins_config());
        assert!(
            reparsed.errors().is_empty(),
            "fixture {name} formatted output must parse cleanly"
        );
        assert_eq!(
            reparsed.syntax().to_string(),
            formatted,
            "fixture {name} formatted output must round-trip losslessly"
        );
    }
}

#[test]
fn formatter_fixtures_match_expected() {
    for &(name, wrap, line_width) in FIXTURES {
        let style = FormatStyle::default()
            .with_wrap(wrap)
            .with_line_width(line_width)
            // This table predates `math-wrap`; pin the breaker so its many
            // Preserve-wrap math fixtures keep testing it (`Auto` would flip
            // them to math preserve). [`MATH_WRAP_FIXTURES`] exercises the knob.
            .with_math_wrap(MathWrap::Break);
        assert_fixture(name, style);
    }
}

#[test]
fn operand_free_conditionals_respect_preserve_wrap() {
    let style = FormatStyle::default()
        .with_wrap(WrapMode::Preserve)
        .with_indent_width(4);
    let input =
        "\\ifPDFTeX\n\\usepackage{lmodern}\n\\fi\n\n\\ifXeTeX \\usepackage{fontspec} \\fi\n";
    let expected =
        "\\ifPDFTeX\n    \\usepackage{lmodern}\n\\fi\n\n\\ifXeTeX \\usepackage{fontspec} \\fi\n";
    assert_eq!(format_with_style(input, style).unwrap(), expected);
    assert_eq!(format_with_style(expected, style).unwrap(), expected);
}

#[test]
fn tikz_group_opener_wraps_when_its_line_exceeds_the_width() {
    let inline =
        "\\begin{axis}\n  \\addplot coordinates {%\n    (0,0) (1,1)%\n  };%\n\\end{axis}\n";
    let wrapped = "\\begin{axis}\n  \\addplot coordinates\n    {%\n      (0,0) (1,1)%\n    };%\n\\end{axis}\n";
    for (line_width, expected) in [(25, inline), (24, wrapped)] {
        let style = FormatStyle::default().with_line_width(line_width);
        for input in [inline, wrapped] {
            assert_eq!(format_with_style(input, style).unwrap(), expected);
        }
    }
}

#[test]
fn tikz_foreach_groups_fit_from_the_preceding_parts_closing_line() {
    let inline = concat!(
        "\\begin{tikzpicture}\n",
        "  % The list closes on its last item.\n",
        "  \\foreach \\x in {%\n",
        "    1234567890123} {%\n",
        "      \\relax%\n",
        "    }%\n",
        "\\end{tikzpicture}\n",
    );
    let body_wrapped = inline.replace("} {%\n      \\relax%\n    }", "}\n  {%\n    \\relax%\n  }");
    let both_wrapped = body_wrapped.replace("in {%", "in\n  {%");
    for (line_width, expected) in [(21, inline), (20, &body_wrapped), (18, &both_wrapped)] {
        let style = FormatStyle::default().with_line_width(line_width);
        for input in [inline, &body_wrapped, &both_wrapped] {
            assert_eq!(format_with_style(input, style).unwrap(), expected);
        }
    }
}

#[test]
fn tikz_foreach_in_prose_rejoins_a_split_header_in_one_pass() {
    let split = "This yields\n\\foreach\n\\x\nin\n{1,2,...,6}\n{\\x, }\n";
    let inline = "This yields \\foreach \\x in {1,2,...,6} {\\x, }\n";
    assert_eq!(format(split).unwrap(), inline);
    assert_format_invariants_with_style(inline, FormatStyle::default());
}

#[test]
fn tikz_foreach_keeps_a_glued_control_space() {
    let tail = "\\foreach \\x in {%\n1,2%\n} {\\x}\\\nafter\n";
    for (prefix, expected_prefix) in [("", ""), ("{a%\n}", "{a%\n}")] {
        let output = format(&format!("{prefix}{tail}")).unwrap();
        assert!(output.starts_with(&format!("{expected_prefix}\\foreach")));
        assert!(output.contains("{\\x}\\\nafter"), "{output}");
        assert_eq!(format(&output).unwrap(), output);
    }
}

#[test]
fn tikz_foreach_wraps_following_prose() {
    let input = "\\foreach \\x in {%\n1,2%\n} {\\x} one two three four five.\n";
    let style = FormatStyle::default().with_line_width(20);
    let output = format_with_style(input, style).unwrap();
    for line in output.lines() {
        assert!(line.len() <= style.line_width, "{output}");
    }
    assert_eq!(format_with_style(&output, style).unwrap(), output);
}

#[test]
fn tikz_foreach_wrapped_opaque_body_opener_is_idempotent() {
    let input = format!(
        "\\foreach \\x in {{%\n1,2%\n}} {{{}%\n}}\n",
        "alpha ".repeat(14).trim_end()
    );
    let output = format(&input).unwrap();
    assert_eq!(format(&output).unwrap(), output);
}

#[test]
fn tikz_foreach_plot_body_keeps_wide_brace_padding() {
    let input = "\\begin{tikzpicture}\n\\begin{axis}\n\\foreach \\a in{1,2}{\\addplot expression {\\a*x};  }\n\\end{axis}\n\\end{tikzpicture}\n";
    let style = FormatStyle::default().with_line_width(53);
    let output = format_with_style(input, style).unwrap();
    assert!(output.contains(";  }"), "{output}");
    assert_eq!(format_with_style(&output, style).unwrap(), output);
}

#[test]
fn tikz_setter_before_a_commented_command_wraps_consistently() {
    let style = FormatStyle::default().with_line_width(25);
    for prefix in ["", "\\relax%\n"] {
        let same_line = format!(
            "\\begin{{tikzpicture}}\n{prefix}\\tikzset{{color=red,line width=1pt}} \\
             \\pgfmathsetmacro{{\\x}}{{1}}% note\n\\draw (0,0) -- (\\x,1);\n\\end{{tikzpicture}}\n"
        );
        let separate_lines = same_line.replace("} \\pgfmathsetmacro", "}\n\\pgfmathsetmacro");
        let formatted = format_with_style(&same_line, style).unwrap();
        assert_eq!(
            format_with_style(&separate_lines, style).unwrap(),
            formatted
        );
        assert_format_invariants_with_style(&same_line, style);
    }
}

#[test]
fn algorithm_float_does_not_grant_semicolon_statement_meaning() {
    let input = "\\begin{algorithm}\nA\\;B\n\\end{algorithm}\n";
    for wrap in [WrapMode::Reflow, WrapMode::Sentence, WrapMode::Preserve] {
        let style = FormatStyle::default().with_wrap(wrap);
        assert_eq!(
            format_with_style(input, style).unwrap(),
            "\\begin{algorithm}\n  A\\;B\n\\end{algorithm}\n"
        );
    }
}

#[test]
fn algorithmic_rows_in_every_wrap_mode() {
    for name in [
        "algorithmic_nested",
        "algorithmic_compact",
        "algorithmic_uppercase",
    ] {
        let input = fs::read_to_string(fixture_path(name, "input.tex")).unwrap();
        let expected = fs::read_to_string(fixture_path(name, "expected.tex")).unwrap();
        let expected = expected
            .lines()
            .map(|line| {
                let columns = line.len() - line.trim_start_matches(' ').len();
                format!("{}{line}\n", " ".repeat(columns))
            })
            .collect::<String>();
        for wrap in [
            WrapMode::Reflow,
            WrapMode::Stable,
            WrapMode::Sentence,
            WrapMode::Semantic,
            WrapMode::Preserve,
        ] {
            let style = FormatStyle::default().with_wrap(wrap).with_indent_width(4);
            assert_eq!(
                format_with_style(&input, style).unwrap(),
                expected,
                "{name} {wrap:?}"
            );
            assert_format_invariants_with_style(&input, style);
            assert_format_invariants_with_style(&input, style.with_line_width(36));
        }
    }
}

#[test]
fn algorithmic_requires_a_complete_block_sequence() {
    for body in [
        "\\For{condition}\n\\State visit",
        "\\For{condition}\\State visit\\EndWhile",
        "\\For{condition}\\State visit\\ENDFOR",
        "\\For\\State visit\\EndFor",
        "\\For{condition}{extra}\\State visit\\EndFor",
        "\\IF{condition}\\ELSE\\ELSIF{other}\\ENDIF",
        "\\Else\\State visit",
    ] {
        let input = format!("\\begin{{algorithmic}}\n{body}\n\\end{{algorithmic}}\n");
        let generic = input.replace("algorithmic", "otherenvironment");
        assert_eq!(
            format(&input).unwrap(),
            format(&generic)
                .unwrap()
                .replace("otherenvironment", "algorithmic")
        );
        assert_format_invariants(&input);
    }
}

#[test]
fn algorithmic_keeps_blank_lines_and_comment_binding() {
    let input = r"\begin{algorithmic}

% Preamble.

\For{condition} \Comment{header}% trailing
\State text\

\EndFor% closer

\end{algorithmic}
";
    let expected = r"\begin{algorithmic}

  % Preamble.

  \For{condition} \Comment{header}% trailing
    \State text\

  \EndFor% closer

\end{algorithmic}
";
    assert_eq!(format(input).unwrap(), expected);
    assert_format_invariants(input);
}

#[test]
fn algorithmic_respects_local_overrides() {
    let input = "\\begin{algorithmic}\n\\For{condition}\\State visit\\EndFor\n\\end{algorithmic}\n";
    let verbatim = declarations(r#"{"environments":{"algorithmic":{"like":"lstlisting"}}}"#);
    assert_eq!(format_declared(input, &verbatim).unwrap(), input);

    let input = format!("\\renewcommand{{\\For}}[1]{{#1}}\n{input}");
    let generic = input.replace("algorithmic", "otherenvironment");
    assert_eq!(
        format(&input).unwrap(),
        format(&generic)
            .unwrap()
            .replace("otherenvironment", "algorithmic")
    );

    let input = r"\begin{algorithmic}
\For{condition}

% badness-format off
   \State     preserve
% badness-format on

\EndFor
\end{algorithmic}
";
    assert!(
        format(input)
            .unwrap()
            .contains("\n   \\State     preserve\n")
    );
    assert_format_invariants(input);
}

#[test]
fn algorithmic_respects_language_local_overrides() {
    for target in [r"{\Require}", r"\Require"] {
        let input = format!(
            "\\algrenewcommand{target}{{+}}\n\\begin{{algorithmic}}\n\\State left\\Require{{}}right\n\\end{{algorithmic}}\n"
        );
        let output = format(&input).unwrap();
        assert!(output.contains(r"\State left\Require{}right"), "{output}");
        assert_format_invariants(&input);
    }
}

#[test]
fn algorithmic_keeps_paragraph_breaks_inside_rows() {
    let input = r"\begin{algorithmic}
\State before\

% comment
\Call{Do}{x} \
\State after
\end{algorithmic}
";
    let output = format(input).unwrap();
    assert!(output.contains("before\\\n\n  % comment"), "{output}");
    assert_format_invariants(input);
}

#[test]
fn algorithmic_keeps_string_operands_inside_rows() {
    let input = r"\begin{algorithmic}
\For{condition}\State Print \string\State. \State Print \string\EndFor.\EndFor
\end{algorithmic}
";
    let expected = r"\begin{algorithmic}
  \For{condition}
    \State Print \string\State.
    \State Print \string\EndFor.
  \EndFor
\end{algorithmic}
";
    assert_eq!(format(input).unwrap(), expected);
    assert_format_invariants(input);
}

#[test]
fn algorithmic_indents_legacy_input_output_and_body_blocks() {
    let input = r"\begin{algorithmic}
\INPUTS[parameters]\STATE input\ENDINPUTS\OUTPUTS\STATE output\ENDOUTPUTS
\BODY\STATE See\GLOBALS first\ENDBODY
\end{algorithmic}
";
    let expected = r"\begin{algorithmic}
  \INPUTS[parameters]
    \STATE input
  \ENDINPUTS
  \OUTPUTS
    \STATE output
  \ENDOUTPUTS
  \BODY
    \STATE See\GLOBALS first
  \ENDBODY
\end{algorithmic}
";
    assert_eq!(format(input).unwrap(), expected);
    assert_format_invariants(input);
}

#[test]
fn algorithm2e_spacing_and_statement_boundaries() {
    for wrap in [
        WrapMode::Sentence,
        WrapMode::Reflow,
        WrapMode::Stable,
        WrapMode::Semantic,
        WrapMode::Preserve,
    ] {
        assert_fixture(
            "issue_193_algorithm_spacing",
            FormatStyle::default()
                .with_wrap(wrap)
                .with_math_wrap(MathWrap::Preserve),
        );
    }
}

#[test]
fn algorithm2e_nested_statements_and_comments() {
    let input = concat!(
        "\\begin{algorithm}\n",
        "\\KwIn{Some   input}\n",
        "First   step\\;Second   step\\; % trailing\n",
        "\\For{each   item}{\\If{test   passes}{Use   $a\\;b$\\;% glued\n",
        "% own line\n",
        "Keep   \\verb|a   b|\\;}Next   step\\;}\n",
        "\\end{algorithm}\n",
    );
    let expected = concat!(
        "\\begin{algorithm}\n",
        "  \\KwIn{Some input}\n",
        "  First step\\;\n",
        "  Second step\\; % trailing\n",
        "  \\For{each item}{\n",
        "    \\If{test passes}{\n",
        "      Use $a\\;b$\\;% glued\n",
        "      % own line\n",
        "      Keep \\verb|a   b|\\;\n",
        "    }\n",
        "    Next step\\;\n",
        "  }\n",
        "\\end{algorithm}\n",
    );
    for wrap in [
        WrapMode::Reflow,
        WrapMode::Sentence,
        WrapMode::Stable,
        WrapMode::Semantic,
        WrapMode::Preserve,
    ] {
        let style = FormatStyle::default().with_wrap(wrap);
        assert_eq!(
            format_with_style(input, style).unwrap(),
            expected,
            "{wrap:?}"
        );
        assert_format_invariants_with_style(input, style);
    }
}

#[test]
fn algorithm2e_signatures_require_scope_and_complete_arguments() {
    for wrap in [WrapMode::Reflow, WrapMode::Sentence, WrapMode::Preserve] {
        let style = FormatStyle::default().with_wrap(wrap);
        for input in [
            "\\KwIn{Some   input}\n\\For{each   item}{body   text}\n",
            "\\begin{algorithm}\n\\For{one   argument}\n\\end{algorithm}\n",
            "\\begin{algorithm}\n\\For[option]{each   item}{body   text}\n\\end{algorithm}\n",
            "\\begin{algorithm}\n\\For(note){each   item}{body   text}\n\\end{algorithm}\n",
            "\\begin{algorithm}\n\\For{each   item}{body   text}{extra}\n\\end{algorithm}\n",
            "\\newcommand{\\For}[2]{#1 #2}\n\\begin{algorithm}\n\\For{each   item}{body   text}\n\\end{algorithm}\n",
        ] {
            let output = format_with_style(input, style).unwrap();
            assert!(
                output.contains("   "),
                "unsupported shape was assigned prose: {output}"
            );
            assert_format_invariants_with_style(input, style);
        }
    }
}

#[test]
fn algorithm2e_groups_keep_private_semicolons_and_comment_edges() {
    for input in [
        "\\begin{algorithm}\n\\For{condition}{\\textbf{one\\; two}\\;\\unknown{three\\;four}\\;}\n\\end{algorithm}\n",
        "\\begin{algorithm}\n\\For{condition}{% opening\nFirst   step\\;% closing\n}\n\\end{algorithm}\n",
        "\\begin{algorithm}\n\\For{condition}{% empty\n}\n\\end{algorithm}\n",
        "\\begin{algorithm}\n\\eIf{condition}{first   step\\;}{second   step\\;}\n\\end{algorithm}\n",
        "\\begin{algorithm}\n\\For{condition}{}\n\\end{algorithm}\n",
    ] {
        for wrap in [
            WrapMode::Reflow,
            WrapMode::Sentence,
            WrapMode::Stable,
            WrapMode::Semantic,
            WrapMode::Preserve,
        ] {
            for line_width in [30, 80] {
                let style = FormatStyle::default()
                    .with_wrap(wrap)
                    .with_line_width(line_width);
                assert_format_invariants_with_style(input, style);
            }
        }
    }
}

#[test]
fn textual_optional_fill_keeps_delimiter_spaces() {
    let style = FormatStyle::default().with_line_width(30);
    for (input, expected) in [
        (
            "\\unknown[alpha, beta, gamma, delta]{tail}\n",
            "\\unknown[alpha, beta, gamma,\n  delta]{tail}\n",
        ),
        (
            "\\unknown[alpha,\nbeta, gamma,\ndelta]{tail}\n",
            "\\unknown[alpha, beta, gamma,\n  delta]{tail}\n",
        ),
        (
            "\\unknown[alpha,% keep\nbeta]{tail}\n",
            "\\unknown[alpha,% keep\n  beta]{tail}\n",
        ),
        (
            "\\unknown[%\nalpha,%\n]{tail}\n",
            "\\unknown[%\n  alpha,%\n]{tail}\n",
        ),
        ("\\unknown[ ]{tail}\n", "\\unknown[ ]{tail}\n"),
        (
            "\\foo[  alpha, beta, gamma, delta  ]{x}\n",
            "\\foo[  alpha, beta, gamma,\n  delta  ]{x}\n",
        ),
    ] {
        assert_eq!(format_with_style(input, style).unwrap(), expected);
        assert_format_invariants_with_style(input, style);
    }
}

#[test]
fn textual_optional_fill_accounts_for_following_arguments() {
    let input = "\\foo[alpha, beta]{abcdefghijkl}\n";
    let style = FormatStyle::default().with_line_width(25);
    assert_eq!(
        format_with_style(input, style).unwrap(),
        "\\foo[alpha,\n  beta]{abcdefghijkl}\n"
    );
    assert_format_invariants_with_style(input, style);
}

#[test]
fn environment_header_comment_does_not_force_argument_wrap() {
    let header = "\\begin{sample}{first second}";
    let style = FormatStyle::default().with_line_width(header.len());
    for comment in ["%", "% A comment longer than the header itself."] {
        let input = format!("{header}{comment}\nBody.\n\\end{{sample}}\n");
        let expected = format!("{header}{comment}\n  Body.\n\\end{{sample}}\n");
        assert_eq!(format_with_style(&input, style).unwrap(), expected);
        assert_format_invariants_with_style(&input, style);
    }
}

#[test]
fn environment_header_keeps_opaque_values_together() {
    let style = FormatStyle::default().with_line_width(70);
    for value in ["section in head/foot", "section in\nhead/foot"] {
        let input = format!(
            "\\begin{{beamercolorbox}}[wd=.5\\paperwidth,ht=\\@tempdimb]{{{value}}}%\nBody.\n\\end{{beamercolorbox}}\n"
        );
        let expected = concat!(
            "\\begin{beamercolorbox}[\n",
            "    wd=.5\\paperwidth,\n",
            "    ht=\\@tempdimb\n",
            "  ]{section in head/foot}%\n",
            "  Body.\n",
            "\\end{beamercolorbox}\n",
        );
        assert_eq!(format_with_style(&input, style).unwrap(), expected);
        assert_format_invariants_with_style(&input, style);
    }
}

#[test]
fn environment_header_keeps_declared_values_together_after_comments() {
    let declaration = "\\NewDocumentEnvironment{sample}{m m}{start}{end}\n\n";
    let style = FormatStyle::default().with_line_width(25);
    for gap in ["", "% keep\n"] {
        let input = format!(
            "{declaration}\\begin{{sample}}{{first}}{gap}{{second argument value}}\nBody.\n\\end{{sample}}\n"
        );
        let formatted = format_with_style(&input, style).unwrap();
        assert!(formatted.contains("{second argument value}"), "{formatted}");
        if !gap.is_empty() {
            assert!(formatted.contains("{first}% keep\n  {second argument value}"));
        }
        assert_format_invariants_with_style(&input, style);
    }
}

#[test]
fn textual_environment_optionals_preserve_invariants() {
    let input = include_str!("fixtures/formatter/environment_textual_optional_edges/input.tex");
    for line_width in [30, 60, 80, 120] {
        assert_format_invariants_with_style(
            input,
            FormatStyle::default().with_line_width(line_width),
        );
    }
}

#[test]
fn package_spacing_preserves_sensitive_content() {
    for input in [
        "\\usepackage[ title={ Some text, with spaces } , draft ]{ demo }\n",
        "\\usepackage[ width=\\figurewidth , draft ]{ demo }\n",
        "\\usepackage[ title=Some text , draft ]{ demo }\n",
        "\\usepackage[ a=1, % keep this comment\n b=2 ]{ demo }\n",
        "\\usepackage{ graphicx, % keep this comment\n xcolor }\n",
        "\\unknown[ a , b ]{ padded }\n",
        "\\item[ padded, text ] body\n",
        "\\newcommand{\\usepackage}[2][]{#1#2}\n\\usepackage[ padded ]{ padded }\n",
    ] {
        for line_width in [20, 40, 80, 120] {
            assert_format_invariants_with_style(
                input,
                FormatStyle::default().with_line_width(line_width),
            );
        }
    }
    assert_eq!(
        format("\\usepackage[ title={ Some text, with spaces } , draft ]{ demo }\n").unwrap(),
        "\\usepackage[title={ Some text, with spaces },draft]{demo}\n",
    );
    for input in [
        "\\unknown[ a , b ]{ padded }\n",
        "\\item[ padded, text ] body\n",
    ] {
        assert_eq!(format(input).unwrap(), input);
    }
    let shadowed = "\\newcommand{\\usepackage}[2][]{#1#2}\n\\usepackage[ padded ]{ padded }\n";
    assert!(
        format(shadowed)
            .unwrap()
            .ends_with("\\usepackage[ padded ]{ padded }\n")
    );
}

#[test]
fn package_options_normalize_before_width_measurement() {
    let padded = "\\usepackage[ letterpaper  , twoside=false , scale=0.8 ]{ geometry }\n";
    let compact = "\\usepackage[letterpaper,twoside=false,scale=0.8]{geometry}\n";
    for line_width in [20, 40, 54, 55, 60, 80] {
        let style = FormatStyle::default().with_line_width(line_width);
        assert_eq!(
            format_with_style(padded, style).unwrap(),
            format_with_style(compact, style).unwrap(),
        );
        assert_format_invariants_with_style(padded, style);
    }
}

#[test]
fn cas_affiliation_formats_as_keyvals() {
    let affiliation = concat!(
        "\\affiliation[1]{\n",
        "  organization={Department of Mathematical Sciences, University of Copenhagen},\n",
        "  addressline={Universitetsparken 5},\n",
        "  city={Copenhagen \\O},\n",
        "  postcode={2100},\n",
        "  country={Denmark}\n",
        "}\n",
    );
    for class in ["cas-sc", "cas-dc"] {
        let input = format!("\\documentclass[a4paper,fleqn]{{{class}}}\n\n{affiliation}");
        assert_eq!(format(&input).unwrap(), input);
        let inline = input.replace("\n  ", "").replace("\n}", "}");
        assert_eq!(format(&inline).unwrap(), input);
        for line_width in [30, 60, 80, 120] {
            assert_format_invariants_with_style(
                &input,
                FormatStyle::default().with_line_width(line_width),
            );
        }
        let short = format!(
            "\\documentclass{{{class}}}\n\n\\affiliation{{city={{Copenhagen}},country={{Denmark}}}}\n"
        );
        assert_eq!(format(&short).unwrap(), short);
    }
}

#[test]
fn cas_class_signature_yields_to_redefinitions() {
    use badness_formatter::formatter::format_node_with_signatures;
    use badness_formatter::semantic::scan_definitions;

    let body = "\\affiliation{red,green,blue,yellow,orange}\n";
    let style = FormatStyle::default().with_line_width(20);
    let generic = format_with_style(body, style).unwrap();
    for definition in [
        "\\newcommand{\\affiliation}[1]{#1}\n",
        "\\RenewDocumentCommand{\\affiliation}{m}{#1}\n",
    ] {
        let input = format!("\\documentclass{{cas-sc}}\n\n{definition}\n{body}");
        let formatted = format_with_style(&input, style).unwrap();
        assert!(formatted.ends_with(&generic), "{formatted}");
        assert_format_invariants_with_style(&input, style);
    }
    let external = scan_definitions(&parse("\\newcommand{\\affiliation}[1]{#1}\n").syntax());
    let root = parse(&format!("\\documentclass{{cas-sc}}\n\n{body}")).syntax();
    let formatted = format_node_with_signatures(&root, style, &external).unwrap();
    assert!(formatted.ends_with(&generic), "{formatted}");

    for class in ["article", "revtex4-2"] {
        let input = format!("\\documentclass{{{class}}}\n\n{body}");
        assert!(
            format_with_style(&input, style)
                .unwrap()
                .ends_with(&generic)
        );
    }
}

#[test]
fn fill_suffix_measurement_keeps_expl3_fallbacks_convergent() {
    let input = concat!(
        "\\ExplSyntaxOn\n",
        "\\cs_new:Npn \\demo: { \\ifx\\one\\two \\helper ",
        "\\example:n { alpha beta alpha beta alpha beta } \\tail \\fi }\n",
        "\\ExplSyntaxOff\n",
    );
    assert_format_invariants_with_style(input, FormatStyle::default().with_line_width(30));
}

#[test]
fn opaque_group_glued_environment_is_preserved_in_every_wrap_mode() {
    let input = fs::read_to_string(fixture_path("opaque_group_glued_environment", "input.tex"))
        .expect("read opaque-group fixture");
    for wrap in [
        WrapMode::Reflow,
        WrapMode::Stable,
        WrapMode::Sentence,
        WrapMode::Semantic,
        WrapMode::Preserve,
    ] {
        let style = FormatStyle::default().with_wrap(wrap);
        assert_eq!(
            format_with_style(&input, style).expect("format opaque group"),
            input,
            "opaque group changed under {wrap:?}"
        );
    }
}

#[test]
fn beamer_bodies_keep_authored_lines() {
    for head in [
        "only<1->",
        "uncover<1->",
        "visible<2>",
        "invisible<2>",
        "onslide<2->",
        "onslide*<2->",
        "onslide+<2->",
        "onslide*",
        "onslide+",
        "action<2-|alert@3>",
        "only<1,3-5>",
        "only<+->",
        "only<.(2)->",
        "only<beamer:2-|handout:1>",
        "only <1- | alert@2>",
        "only",
        "uncover",
    ] {
        let input = format!(
            "\\begin{{frame}}\n\\{head}{{\n\\includegraphics[width=\\linewidth]{{images/og.pdf}}\nA short\nsecond line.\n}}\n\\end{{frame}}\n"
        );
        let expected = format!(
            "\\begin{{frame}}\n  \\{head}{{\n    \\includegraphics[width=\\linewidth]{{images/og.pdf}}\n    A short\n    second line.\n  }}\n\\end{{frame}}\n"
        );
        for wrap in [
            WrapMode::Reflow,
            WrapMode::Stable,
            WrapMode::Sentence,
            WrapMode::Semantic,
            WrapMode::Preserve,
        ] {
            let style = FormatStyle::default().with_wrap(wrap);
            assert_eq!(
                format_with_style(&input, style).unwrap(),
                expected,
                "{head}, {wrap:?}"
            );
            assert_format_invariants_with_style(&input, style);
        }
    }
}

#[test]
fn beamer_overlay_in_table_fallback_is_idempotent() {
    let input = r"\begin{tabular}{ll}
\hline
\multicolumn{1}{l}{\onslide<2->{ Heading}} & Right \\
\hline
\onslide<3->{Left} & \onslide<3->{Right} \\
\hline
\end{tabular}
";
    assert_format_invariants(input);

    let multiline = input.replace("{ Heading}", "{\nHeading}");
    let output = format_with_style(&multiline, FormatStyle::default()).unwrap();
    assert!(output.contains("\\onslide<2->{\n"), "{output}");
    assert_format_invariants(&multiline);
}

#[test]
fn beamer_inline_bodies_do_not_reflow_to_width() {
    let input = "Before \\only<2->{a long inline body with several words} after.\n";
    let style = FormatStyle::default().with_line_width(32);
    let output = format_with_style(input, style).unwrap();
    assert!(
        output.contains("\\only<2->{a long inline body with several words}"),
        "{output}"
    );
    assert_format_invariants_with_style(input, style);
}

#[test]
fn beamer_alternative_bodies_and_comments_keep_lines() {
    for input in [
        "\\alt<2>{\n  First\n  branch\n}{\n  Second\n  branch\n}\n",
        "\\temporal<2>{\n  Before\n}{\n  During\n}{\n  After\n}\n",
        "\\only{\n  A\n}<2->\n",
        "\\only<2->{% keep opener\n  A% keep body\n}\n",
        "\\only<2->{\n\n  A\n\n}\n",
        "\\only<2->{\n  \\uncover<3->{\n    A\n  }\n}\n",
        "\\only<2->{\n  \\begin{itemize}\n    \\item A\n  \\end{itemize}\n}\n",
        "\\only<2->{\n}\n",
        "\\only<2->{first\n  second}\n",
        "\\only<2->{ first\n  second }\n",
        "\\only<2->{% empty body\n}\n",
        "\\only% keep head\n<2->{\n  A\n}\n",
        "\\alt{\n  First\n}{\n  Second\n}<2>\n",
    ] {
        assert_eq!(format(input).unwrap(), input);
        assert_format_invariants(input);
    }
}

#[test]
fn beamer_body_policy_requires_a_complete_wrapper_shape() {
    for (input, expected) in [
        ("\\other<2->{\n  A\n}\n", "\\other<2->{ A }\n"),
        ("\\only<2-{\n  A\n}\n", "\\only<2-{ A }\n"),
        ("\\only<2>text{\n  A\n}\n", "\\only<2>text{ A }\n"),
        ("\\only*<2>{\n  A\n}\n", "\\only*<2>{ A }\n"),
        ("\\alt<2>{\n  A\n}\n", "\\alt<2>{ A }\n"),
        ("\\temporal{\n  A\n}{B}{C}\n", "\\temporal{ A }{B}{C}\n"),
        ("\\only<2->{A}{\n  B\n}\n", "\\only<2->{A}{ B }\n"),
        ("\\only{A}{\n  B\n}\n", "\\only{A}{ B }\n"),
        (
            "\\onslide<2-> text {\n  A\n}\n",
            "\\onslide<2-> text { A }\n",
        ),
    ] {
        assert_eq!(format(input).unwrap(), expected, "{input}");
        assert_format_invariants(input);
    }
}

/// Fixtures for the `math-wrap` knob (display-math break policy) and its `auto`
/// derivation from the wrap mode. Scope: `\[...\]`, `$$...$$`, and non-grid math
/// environments; grids and inline math are untouched by the knob.
const MATH_WRAP_FIXTURES: &[(&str, WrapMode, MathWrap, usize)] = &[
    // `Auto` under a Preserve wrap resolves to math preserve: authored line
    // breaks inside the display body survive as hard breaks at the body indent
    // (width ignored), while in-line content still normalizes (operator
    // spacing, brace stripping). Issue #42's motivating equation: the
    // `\qtextq{for all} m \in \bN^*` qualifier stays on its authored line
    // instead of chaining into the relation column.
    (
        "math_wrap_preserve_authored",
        WrapMode::Preserve,
        MathWrap::Auto,
        80,
    ),
    // The same policy through the non-grid `equation` environment route.
    (
        "math_wrap_preserve_equation_env",
        WrapMode::Preserve,
        MathWrap::Auto,
        80,
    ),
    // `single-line` never inserts breaks: a long body joins onto one line and
    // overflows the width, matching inline math's behavior.
    (
        "math_wrap_single_line",
        WrapMode::Preserve,
        MathWrap::SingleLine,
        80,
    ),
    // An explicit `break` decouples from the Preserve wrap: prose keeps
    // authored breaks while display math still re-breaks at its operators.
    (
        "math_wrap_break_under_preserve",
        WrapMode::Preserve,
        MathWrap::Break,
        80,
    ),
    // The leading-`\label` split runs under every policy, not just the breaker:
    // under math preserve the label still lands on its own line while the authored
    // break inside the formula survives.
    (
        "math_wrap_label_splits_under_preserve",
        WrapMode::Preserve,
        MathWrap::Auto,
        80,
    ),
    // Issue #155: a block environment used as an inline math atom hangs from
    // its actual start column. Its closer sits under `\begin{aligned}`, and its
    // body is one indent step deeper, independent of the enclosing equation's
    // base indentation.
    (
        "issue_155_nested_aligned",
        WrapMode::Preserve,
        MathWrap::Preserve,
        80,
    ),
    // Issue #141: a final `\\<newline>` is one control-symbol token whose
    // embedded newline already separates the body from its closer. Math grids
    // may absorb that break into their closing frame and still align; generic
    // environments and display math must not add a second, blank line.
    (
        "issue_141_trailing_control_newline",
        WrapMode::Preserve,
        MathWrap::Preserve,
        80,
    ),
];

#[test]
fn math_wrap_fixtures_match_expected() {
    for &(name, wrap, math_wrap, line_width) in MATH_WRAP_FIXTURES {
        let style = FormatStyle::default()
            .with_wrap(wrap)
            .with_math_wrap(math_wrap)
            .with_line_width(line_width);
        assert_fixture(name, style);
    }
}

#[test]
fn math_multiline_siblings_have_separate_blocks() {
    let input = r"\[
\begin{bmatrix}a&b\\c&d\end{bmatrix},
\qquad \text{and} \qquad
\begin{bmatrix}e&f\\g&h\end{bmatrix},
\qquad \text{and} \qquad
\begin{bmatrix}i&j\\k&l\end{bmatrix}
\]";
    let expected = r"\[
    \begin{bmatrix}
        a & b \\
        c & d
    \end{bmatrix},
    \qquad \text{and} \qquad
    \begin{bmatrix}
        e & f \\
        g & h
    \end{bmatrix},
    \qquad \text{and} \qquad
    \begin{bmatrix}
        i & j \\
        k & l
    \end{bmatrix}
\]
";
    for line_width in [0, 40, 80, 200] {
        let style = FormatStyle::default()
            .with_line_width(line_width)
            .with_indent_width(4);
        for source in [input.to_string(), input.replace('\n', " ")] {
            assert_eq!(format_with_style(&source, style).unwrap(), expected);
            assert_format_invariants_with_style(&source, style);
        }
    }
}

#[test]
fn math_multiline_siblings_keep_comments_and_suffixes() {
    for (input, expected) in [
        (
            r"\[
\begin{aligned}a&=b\\c&=d\end{aligned}, % first block
% between blocks
\qquad \text{or} \qquad % connector
\begin{cases}e&f\\g&h\end{cases}.
\]",
            r"\[
  \begin{aligned}
    a & = b \\
    c & = d
  \end{aligned}, % first block
  % between blocks
  \qquad \text{or} \qquad % connector
  \begin{cases}
    e & f \\
    g & h
  \end{cases}.
\]
",
        ),
        (
            r"\[
\left(\begin{bmatrix}a&b\end{bmatrix}\right)^2,
\quad
\left(\begin{bmatrix}c&d\end{bmatrix}\right)^2.
\]",
            r"\[
  \left( \begin{bmatrix}
           a & b
         \end{bmatrix} \right)^2,
  \quad
  \left( \begin{bmatrix}
           c & d
         \end{bmatrix} \right)^2.
\]
",
        ),
        (
            r"\[
\begin{bmatrix}a&b\end{bmatrix},\\[2pt]
\begin{bmatrix}c&d\end{bmatrix}
\]",
            r"\[
  \begin{bmatrix}
    a & b
  \end{bmatrix},\\[2pt]
  \begin{bmatrix}
    c & d
  \end{bmatrix}
\]
",
        ),
        (
            r"\[
\begin{bmatrix}a&b\end{bmatrix}\\[2pt]
A=\begin{bmatrix}c&d\end{bmatrix}
\]",
            r"\[
  \begin{bmatrix}
    a & b
  \end{bmatrix}\\[2pt]
  A = \begin{bmatrix}
        c & d
      \end{bmatrix}
\]
",
        ),
    ] {
        assert_eq!(format(input).unwrap(), expected);
        assert_format_invariants(input);
    }
}

#[test]
fn math_multiline_siblings_retain_the_first_prefix() {
    let input = r"\begin{equation}
A=\begin{bmatrix}a&b\end{bmatrix}, \quad
\begin{bmatrix}c&d\end{bmatrix}.
\end{equation}";
    let expected = r"\begin{equation}
  A = \begin{bmatrix}
        a & b
      \end{bmatrix},
  \quad
  \begin{bmatrix}
    c & d
  \end{bmatrix}.
\end{equation}
";
    assert_eq!(format(input).unwrap(), expected);
    assert_format_invariants(input);
}

#[test]
fn math_multiline_siblings_respect_explicit_wrap_modes_and_inline_math() {
    let body = r"\begin{bmatrix}a&b\end{bmatrix}, \qquad \begin{bmatrix}c&d\end{bmatrix}";
    for (input, math_wrap) in [
        (format!("\\[{body}\\]"), MathWrap::Preserve),
        (format!("\\[{body}\\]"), MathWrap::SingleLine),
        (format!("${body}$"), MathWrap::Break),
    ] {
        let style = FormatStyle::default().with_math_wrap(math_wrap);
        let formatted = format_with_style(&input, style).unwrap();
        assert!(formatted.contains(r"\end{bmatrix}, \qquad \begin{bmatrix}"));
        assert_format_invariants_with_style(&input, style);
    }
}

#[test]
fn math_comments_in_groups_do_not_create_environment_boundaries() {
    let input = "\\[{a % inside group\n b} c\\]";
    let expected = "\\[\n  {a % inside group\n   b} c\n\\]\n";
    assert_eq!(format(input).unwrap(), expected);
    assert_format_invariants(input);
}

#[test]
fn display_math_leading_labels_preserve_comments() {
    let input = r"\begin{equation}
  % a comment
  \label{eq:a}
  \begin{cases}
    a = b \\
    c = d
  \end{cases}
\end{equation}
";
    let display = r"\[
  % first label
  \label{first} % trailing comment
  % second label
  \label{second} a=b\label{tail}
\]
";
    let expected_display = r"\[
  % first label
  \label{first} % trailing comment
  % second label
  \label{second}
  a = b\label{tail}
\]
";

    for math_wrap in [
        MathWrap::Auto,
        MathWrap::Preserve,
        MathWrap::SingleLine,
        MathWrap::Break,
    ] {
        let style = FormatStyle::default()
            .with_math_wrap(math_wrap)
            .with_indent_width(2);
        assert_eq!(format_with_style(input, style).unwrap(), input);
        assert_format_invariants_with_style(input, style);
        assert_eq!(format_with_style(display, style).unwrap(), expected_display);
        assert_format_invariants_with_style(display, style);
    }
}

#[test]
fn math_grid_leading_label_has_its_own_line() {
    let authored = include_str!("fixtures/formatter/issue_201_align_leading_label/input.tex");
    let expected = include_str!("fixtures/formatter/issue_201_align_leading_label/expected.tex")
        .replace("\n  ", "\n    ");
    for wrap in [WrapMode::Preserve, WrapMode::Reflow, WrapMode::Sentence] {
        for math_wrap in [
            MathWrap::Auto,
            MathWrap::Preserve,
            MathWrap::SingleLine,
            MathWrap::Break,
        ] {
            let style = FormatStyle::default()
                .with_wrap(wrap)
                .with_math_wrap(math_wrap)
                .with_indent_width(4);
            assert_eq!(format_with_style(authored, style).unwrap(), expected);
            assert_format_invariants_with_style(authored, style);

            let input = authored.replace("\\label{a}\n    a", "\\label{a} a");
            assert_eq!(format_with_style(&input, style).unwrap(), expected);
            assert_format_invariants_with_style(&input, style);
        }
    }
}

#[test]
fn math_grid_leading_labels_preserve_comments_and_row_content() {
    for (input, expected) in [
        (
            "\\begin{align}\n\\label{first} % first label\n% second label\n\\label{second}\na&=b\\\\\nc&=d\\label{tail}\n\\end{align}\n",
            "\\begin{align}\n    \\label{first} % first label\n    % second label\n    \\label{second}\n    a & = b             \\\\\n    c & = d\\label{tail}\n\\end{align}\n",
        ),
        (
            "\\begin{align}\n\\label{first}\\label{second}a&=b\\\\\nc&=d\n\\end{align}\n",
            "\\begin{align}\n    \\label{first}\n    \\label{second}\n    a & = b \\\\\n    c & = d\n\\end{align}\n",
        ),
        (
            "\\begin{align}\na&=b\\\\\n\\label{second}c&=d\n\\end{align}\n",
            "\\begin{align}\n    a               & = b \\\\\n    \\label{second}c & = d\n\\end{align}\n",
        ),
        (
            "\\begin{align}\n\\label{first}{a+b}&=c\\\\\nd&=e\n\\end{align}\n",
            "\\begin{align}\n    \\label{first}{a+b} & = c \\\\\n    d                  & = e\n\\end{align}\n",
        ),
        (
            "\\begin{tabular}{ll}\n\\label{a}a&b\\\\\nc&d\n\\end{tabular}\n",
            "\\begin{tabular}{ll}\n    \\label{a}a & b \\\\\n    c          & d\n\\end{tabular}\n",
        ),
        (
            "\\begin{equation}\n\\begin{aligned}\n\\label{a}a&=b\\\\\nc&=d\n\\end{aligned}\n\\end{equation}\n",
            "\\begin{equation}\n    \\begin{aligned}\n        \\label{a}\n        a & = b \\\\\n        c & = d\n    \\end{aligned}\n\\end{equation}\n",
        ),
    ] {
        for wrap in [WrapMode::Preserve, WrapMode::Reflow, WrapMode::Sentence] {
            let style = FormatStyle::default()
                .with_wrap(wrap)
                .with_math_wrap(MathWrap::Preserve)
                .with_indent_width(4);
            assert_eq!(format_with_style(input, style).unwrap(), expected);
            assert_format_invariants_with_style(input, style);
        }
    }
}

#[test]
fn nested_multlined_preserves_long_math_lines() {
    let input = r"\begin{align}
  a + b + c + d + e + f + g + h + i + j + k + l & = \begin{multlined}
    x_1 + x_2 + x_3 + x_4 + x_5 + x_6 + x_7 + x_8 + x_9
  \end{multlined}
\end{align}
";
    let expected = r"\begin{align}
    a + b + c + d + e + f + g + h + i + j + k + l & = \begin{multlined}
                                                          x_1 + x_2 + x_3 + x_4 + x_5 + x_6 + x_7 + x_8 + x_9
                                                      \end{multlined}
\end{align}
";
    let style = FormatStyle::default()
        .with_wrap(WrapMode::Reflow)
        .with_math_wrap(MathWrap::Preserve)
        .with_indent_width(4)
        .with_line_width(80);

    assert_eq!(format_with_style(input, style).unwrap(), expected);
    assert_format_invariants_with_style(input, style);
}

/// Run one `input.tex`/`expected.tex` fixture pair under `style`, asserting the
/// output matches and holds the formatter invariants (idempotence, clean parse,
/// losslessness).
fn assert_fixture(name: &str, style: FormatStyle) {
    let input = fs::read_to_string(fixture_path(name, "input.tex"))
        .unwrap_or_else(|e| panic!("read {name}/input.tex: {e}"));
    let expected = fs::read_to_string(fixture_path(name, "expected.tex"))
        .unwrap_or_else(|e| panic!("read {name}/expected.tex: {e}"));

    // The input must parse cleanly (the formatter only handles clean parses).
    assert!(
        parse(&input).errors().is_empty(),
        "fixture {name} input must parse without diagnostics"
    );

    let formatted =
        format_with_style(&input, style).unwrap_or_else(|e| panic!("format {name}: {e}"));
    assert_eq!(formatted, expected, "fixture {name} output mismatch");

    // The formatted output is idempotent (under the same style), clean, and
    // lossless.
    assert_eq!(
        format_with_style(&formatted, style).expect("reformat"),
        formatted,
        "fixture {name} is not idempotent"
    );
    assert!(
        parse(&formatted).errors().is_empty(),
        "fixture {name} formatted output must parse cleanly"
    );
    assert_eq!(
        reconstruct(&formatted),
        formatted,
        "fixture {name} formatted output must round-trip"
    );
}

#[test]
fn tikzcd_trailing_arrows_have_structural_line_breaks() {
    for (options, separator) in [("", "&"), (r"[ampersand replacement=\&]", r"\&")] {
        for rows in [
            format!("A {separator} B"),
            format!("A {separator} B \\\\\n  C {separator} D"),
        ] {
            let expected = format!(
                "\\begin{{tikzcd}}{options}\n  {rows}\n  \\arrow[\"f\", from=1-1, to=1-2]\n  \\ar[from=1-1, to=1-2, bend left]\n\\end{{tikzcd}}\n"
            );
            for input in [expected.clone(), expected.replace('\n', " ")] {
                for wrap in [
                    WrapMode::Reflow,
                    WrapMode::Stable,
                    WrapMode::Sentence,
                    WrapMode::Semantic,
                    WrapMode::Preserve,
                ] {
                    for math_wrap in [MathWrap::Auto, MathWrap::Break, MathWrap::Preserve] {
                        let style = FormatStyle::default()
                            .with_wrap(wrap)
                            .with_math_wrap(math_wrap);
                        assert_eq!(format_with_style(&input, style).unwrap(), expected);
                        assert_format_invariants_with_style(&input, style);
                    }
                }
            }
        }
    }
}

#[test]
fn tikzcd_trailing_arrows_preserve_labels_and_comments() {
    let input = r#"\begin{tikzcd}% diagram
A & B \\
C & D % cells
% first arrow
\arrow["{f,g}_{x}", from={1-1}, to=1-2] % f
% second arrow
\ar[from=1-1, to={2-1}]
% final comment
\end{tikzcd}
"#;
    let expected = r#"\begin{tikzcd}% diagram
  A & B \\
  C & D % cells
  % first arrow
  \arrow["{f,g}_{x}", from={1-1}, to=1-2] % f
  % second arrow
  \ar[from=1-1, to={2-1}]
  % final comment
\end{tikzcd}
"#;
    assert_eq!(format(input).unwrap(), expected);
    assert_format_invariants(input);
}

#[test]
fn tikzcd_long_trailing_arrows_do_not_widen_rows() {
    let arrow = r#"\arrow["a deliberately long label with {nested, content} that exceeds the line width", from=1-1, to=1-2]"#;
    for (rows, formatted_rows) in [
        (r"A & BBB \\ CCC & D", "    A   & BBB \\\\\n    CCC & D"),
        (r"A & B \\ C &", "    A & B \\\\\n    C & "),
        (r"A \\", r"    A \\"),
    ] {
        let input = format!("\\begin{{tikzcd}}{rows} {arrow}\\end{{tikzcd}}");
        let expected =
            format!("\\begin{{tikzcd}}\n{formatted_rows}\n    {arrow}\n\\end{{tikzcd}}\n");
        let style = FormatStyle::default()
            .with_line_width(40)
            .with_indent_width(4);
        assert_eq!(format_with_style(&input, style).unwrap(), expected);
        assert_format_invariants_with_style(&input, style);
    }
}

#[test]
fn tikzcd_cell_relative_arrows_keep_their_grid_alignment() {
    let input = r"\begin{tikzcd}
A \arrow[r] & BBB \\
CCC \arrow[r] & D
\end{tikzcd}
";
    let expected = r"\begin{tikzcd}
  A \arrow[r]   & BBB \\
  CCC \arrow[r] & D
\end{tikzcd}
";
    assert_eq!(format(input).unwrap(), expected);
    assert_format_invariants(input);

    let input = input.replace("\\end{tikzcd}", "\\arrow[from=1-1, to=1-2]\n\\end{tikzcd}");
    let expected = expected.replace(
        "\\end{tikzcd}",
        "  \\arrow[from=1-1, to=1-2]\n\\end{tikzcd}",
    );
    assert_eq!(format(&input).unwrap(), expected);
    assert_format_invariants(&input);
}

#[test]
fn tikzcd_arrow_suffix_requires_explicit_top_level_endpoints() {
    for arrow in [
        r#"\arrow["f,from=1-1,to=1-2"]"#,
        r"\arrow[label={from=1-1,to=1-2}]",
        r"\arrow[from=1-1]",
        r"\arrow[to=1-2]",
        r"\arrow[from=,to=1-2]",
        r"\arrow[from=1-1,to=1-2,from=]",
        r"\arrow[from=1-1,to=1-2]{r}",
        r"\arrow[from=1-1,to=1-2][extra]",
        r"\other[from=1-1,to=1-2]",
        r"{\arrow[from=1-1,to=1-2]}",
        r"\arrow[from=1-1,to=1-2] X",
    ] {
        let input = format!("\\begin{{tikzcd}}\nA & B \\\\\nC & D {arrow}\n\\end{{tikzcd}}\n");
        let formatted = format(&input).unwrap();
        assert!(
            formatted.contains(&format!("\n  C & D {arrow}\n")),
            "{formatted}"
        );
        assert_format_invariants(&input);
    }
    let input = "\\begin{align}\nA & B \\\\\nC & D \\arrow[from=1-1,to=1-2]\n\\end{align}\n";
    assert!(format(input).unwrap().contains("\n  C & D \\arrow["));
    assert_format_invariants(input);
}

#[test]
fn tikzcd_trailing_arrows_respect_format_suppression() {
    let input = "% badness-format skip\n\\begin{tikzcd}\nA & B \\\\\nC & D \\arrow[from=1-1,to=1-2] \\arrow[from=1-1,to=2-1]\n\\end{tikzcd}\n";
    assert_eq!(format(input).unwrap(), input);
    assert_format_invariants(input);
}

#[test]
fn math_grid_intertext_has_its_own_line() {
    for command in ["intertext", "shortintertext"] {
        for environment in ["align", "align*", "gather", "gather*"] {
            let (first, second) = if environment.starts_with("align") {
                ("a & b", "c & d")
            } else {
                ("a = b", "c = d")
            };
            for terminator in ["", r" \\", r" \\*[2pt]"] {
                let expected = format!(
                    "\\begin{{{environment}}}\n    {first}{terminator}\n    \\{command}{{hello world}}\n    {second}\n\\end{{{environment}}}\n"
                );
                for input in [expected.clone(), expected.replace('\n', " ")] {
                    for wrap in [WrapMode::Preserve, WrapMode::Reflow, WrapMode::Sentence] {
                        let style = FormatStyle::default().with_wrap(wrap).with_indent_width(4);
                        assert_eq!(format_with_style(&input, style).unwrap(), expected);
                        assert_format_invariants_with_style(&input, style);
                    }
                }
            }
        }
    }
}

#[test]
fn math_grid_intertext_keeps_formula_groups_and_comments() {
    for command in ["intertext", "shortintertext"] {
        for (body, expected_body) in [
            (
                format!("a & b \\{command}{{hello world}}{{c}} & d"),
                format!("    a   & b\n    \\{command}{{hello world}}\n    {{c}} & d"),
            ),
            (
                format!("a & b\n% explanation\n\\{command}{{hello world}} c & d"),
                format!("    a & b\n    % explanation\n    \\{command}{{hello world}}\n    c & d"),
            ),
            (
                format!("a & b \\{command}{{hello world}} % explanation\nc & d"),
                format!("    a & b\n    \\{command}{{hello world}} % explanation\n    c & d"),
            ),
            (
                format!("a & b % equation\n\\{command}{{hello world}} c & d"),
                format!("    a & b % equation\n    \\{command}{{hello world}}\n    c & d"),
            ),
        ] {
            let input = format!("\\begin{{align*}}\n{body}\n\\end{{align*}}\n");
            let expected = format!("\\begin{{align*}}\n{expected_body}\n\\end{{align*}}\n");
            for wrap in [WrapMode::Preserve, WrapMode::Reflow, WrapMode::Sentence] {
                let style = FormatStyle::default().with_wrap(wrap).with_indent_width(4);
                assert_eq!(format_with_style(&input, style).unwrap(), expected);
                assert_format_invariants_with_style(&input, style);
            }
        }
    }
}

#[test]
fn math_grid_intertext_requires_a_top_level_text_argument() {
    for command in ["intertext", "shortintertext"] {
        for body in [
            format!("a & {{\\{command}{{hello world}}}} c & d"),
            format!("a & \\{command}[o]{{hello world}} c & d"),
            format!("a & \\{command} c & d"),
        ] {
            let input = format!("\\begin{{align*}}\n{body}\n\\end{{align*}}\n");
            let expected = format!("\\begin{{align*}}\n  {body}\n\\end{{align*}}\n");
            assert_eq!(format(&input).unwrap(), expected);
            assert_format_invariants(&input);
        }
        let input = format!(
            "\\begin{{tabular}}{{ll}}\na & \\{command}{{hello world}} c \\\\\n\\end{{tabular}}\n"
        );
        let expected = input.replace("\na &", "\n  a &");
        assert_eq!(format(&input).unwrap(), expected);
        assert_format_invariants(&input);

        let input = format!(
            "\\renewcommand{{\\{command}}}[2]{{#1#2}}\n\\begin{{align*}}\na & \\{command}{{left}}{{right}}c & d\n\\end{{align*}}\n"
        );
        assert!(
            format(&input)
                .unwrap()
                .contains(&format!("\n  a & \\{command}{{left}}{{right}}c & d\n"))
        );
        assert_format_invariants(&input);
    }
}

#[test]
fn math_expression_alignment_shares_the_expression_column() {
    for (input, expected) in [
        (
            "\\[x = aaaaaaaaaaaa \\in bbbbbbbbbbbb\\]\n",
            "\\[\n  x =   aaaaaaaaaaaa\n    \\in bbbbbbbbbbbb\n\\]\n",
        ),
        (
            "\\[x \\in aaaaaaaaaaaa = bbbbbbbbbbbb\\]\n",
            "\\[\n  x \\in aaaaaaaaaaaa\n    =   bbbbbbbbbbbb\n\\]\n",
        ),
        (
            "\\[x = aaaaaaaaaaaa :=_i bbbbbbbbbbbb \\in cccccccccccc\\]\n",
            "\\[\n  x =    aaaaaaaaaaaa\n    :=_i bbbbbbbbbbbb\n    \\in  cccccccccccc\n\\]\n",
        ),
        (
            "\\[x = aaaaaaaaaaaa + bbbbbbbbbbbb \\in cccccccccccc + dddddddddddd\\]\n",
            "\\[\n  x =   aaaaaaaaaaaa\n        + bbbbbbbbbbbb\n    \\in cccccccccccc\n        + dddddddddddd\n\\]\n",
        ),
        (
            "\\[x = aaaaaa \\Longleftrightarrow bbbbbbb\\]\n",
            "\\[\n  x\n  =                   aaaaaa\n  \\Longleftrightarrow bbbbbbb\n\\]\n",
        ),
        (
            "\\[x = (a \\leq b) \\in cccccccccccc\\]\n",
            "\\[\n  x =   (a \\leq b)\n    \\in cccccccccccc\n\\]\n",
        ),
        (
            "\\[x \\in aaaaaaaaaaaa =\\]\n",
            "\\[\n  x \\in aaaaaaaaaaaa =\n\\]\n",
        ),
    ] {
        let style = FormatStyle::default()
            .with_line_width(30)
            .with_math_wrap(MathWrap::Break);
        assert_eq!(format_with_style(input, style).unwrap(), expected);
        check_format_invariants(input, style, LexConfig::default()).unwrap();
    }
}

#[test]
fn math_expression_alignment_counts_padding_toward_width() {
    for (input, width, expected) in [
        (
            "\\[x = aaaaaaaaaaaaaaa \\in b\\]\n",
            23,
            "\\[\n  x =   aaaaaaaaaaaaaaa\n    \\in b\n\\]\n",
        ),
        (
            "\\[x = aaaaaaaaaaaaaaa \\in b\\]\n",
            22,
            "\\[\n  x\n  =   aaaaaaaaaaaaaaa\n  \\in b\n\\]\n",
        ),
        (
            "\\[x \\in a = bbbbbbbbbbbbbbb\\]\n",
            22,
            "\\[\n  x\n  \\in a\n  =   bbbbbbbbbbbbbbb\n\\]\n",
        ),
        (
            "\\[x \\in aaaaaaaaaaaaaaa =\\]\n",
            23,
            "\\[\n  x \\in aaaaaaaaaaaaaaa\n    =\n\\]\n",
        ),
    ] {
        let style = FormatStyle::default()
            .with_line_width(width)
            .with_math_wrap(MathWrap::Break);
        let formatted = format_with_style(input, style).unwrap();
        assert_eq!(formatted, expected);
        assert!(formatted.lines().all(|line| line.chars().count() <= width));
        check_format_invariants(input, style, LexConfig::default()).unwrap();
    }
}

#[test]
fn math_expression_alignment_counts_indentation() {
    let input = "\\begin{quote}\n\\[x = aaaaaaaaaaaaaaa \\in b\\]\n\\end{quote}\n";
    let style = FormatStyle::default()
        .with_line_width(24)
        .with_math_wrap(MathWrap::Break);
    let formatted = format_with_style(input, style).unwrap();
    assert_eq!(
        formatted,
        "\\begin{quote}\n  \\[\n    x\n    =   aaaaaaaaaaaaaaa\n    \\in b\n  \\]\n\\end{quote}\n"
    );
    assert!(formatted.lines().all(|line| line.chars().count() <= 24));
    check_format_invariants(input, style, LexConfig::default()).unwrap();
}

#[test]
fn math_expression_alignment_keeps_flat_spacing() {
    for line_width in [0, 80] {
        let input = "\\[x = a \\in b\\]\n";
        let style = FormatStyle::default()
            .with_line_width(line_width)
            .with_math_wrap(MathWrap::Break);
        assert_eq!(
            format_with_style(input, style).unwrap(),
            "\\[\n  x = a \\in b\n\\]\n"
        );
        check_format_invariants(input, style, LexConfig::default()).unwrap();
    }
}

#[test]
fn semantic_wrap_respects_line_width() {
    let style = FormatStyle::default()
        .with_wrap(WrapMode::SemanticWrap)
        .with_line_width(20);
    for (input, expected) in [
        (
            "Alpha beta gamma delta epsilon. Next sentence.\n",
            "Alpha beta gamma\ndelta epsilon.\nNext sentence.\n",
        ),
        ("One. Two.\n", "One.\nTwo.\n"),
        (
            "Alpha beta\ngamma delta epsilon zeta eta. Next.\n",
            "Alpha beta\ngamma delta epsilon\nzeta eta.\nNext.\n",
        ),
        (
            "\\begin{itemize}\n\\item Alpha beta gamma delta epsilon. Next.\n\\end{itemize}\n",
            "\\begin{itemize}\n  \\item Alpha beta\n        gamma delta\n        epsilon.\n        Next.\n\\end{itemize}\n",
        ),
        (
            "\\section[\\emph{alpha beta gamma delta epsilon}]{Title}\n",
            "\\section[\\emph{alpha\nbeta gamma delta\nepsilon}]{Title}\n",
        ),
    ] {
        assert_eq!(format_with_style(input, style).unwrap(), expected);
        check_format_invariants(input, style, LexConfig::default()).unwrap();
    }
}

#[test]
fn sentence_and_semantic_modes_separate_width_from_authored_breaks() {
    let input = "Alpha beta\ngamma delta epsilon zeta eta. Next.\n";
    for (mode, at_width, unlimited) in [
        (
            WrapMode::Sentence,
            "Alpha beta gamma delta epsilon zeta eta.\nNext.\n",
            "Alpha beta gamma delta epsilon zeta eta.\nNext.\n",
        ),
        (
            WrapMode::SentenceWrap,
            "Alpha beta gamma\ndelta epsilon zeta\neta.\nNext.\n",
            "Alpha beta gamma delta epsilon zeta eta.\nNext.\n",
        ),
        (
            WrapMode::Semantic,
            "Alpha beta\ngamma delta epsilon zeta eta.\nNext.\n",
            "Alpha beta\ngamma delta epsilon zeta eta.\nNext.\n",
        ),
        (
            WrapMode::SemanticWrap,
            "Alpha beta\ngamma delta epsilon\nzeta eta.\nNext.\n",
            "Alpha beta\ngamma delta epsilon zeta eta.\nNext.\n",
        ),
    ] {
        for (line_width, expected) in [(20, at_width), (0, unlimited)] {
            let style = FormatStyle::default()
                .with_wrap(mode)
                .with_line_width(line_width);
            assert_eq!(
                format_with_style(input, style).unwrap(),
                expected,
                "{mode:?}"
            );
            check_format_invariants(input, style, LexConfig::default()).unwrap();
        }
    }
}

#[test]
fn sentence_and_semantic_wrap_with_zero_width_use_unwrapped_prose_layout() {
    let input =
        fs::read_to_string(fixture_path("prose_arg_in_group_refills", "input.tex")).unwrap();
    for (plain, wrapped) in [
        (WrapMode::Sentence, WrapMode::SentenceWrap),
        (WrapMode::Semantic, WrapMode::SemanticWrap),
    ] {
        let style = FormatStyle::default().with_wrap(plain).with_line_width(0);
        assert_eq!(
            format_with_style(&input, style.with_wrap(wrapped)).unwrap(),
            format_with_style(&input, style).unwrap(),
            "{wrapped:?}",
        );
    }
}

#[test]
fn inline_prose_preserves_spaces_inside_delimiters() {
    for wrap in [
        WrapMode::Preserve,
        WrapMode::Reflow,
        WrapMode::Stable,
        WrapMode::Sentence,
        WrapMode::Semantic,
    ] {
        let style = FormatStyle::default().with_wrap(wrap);
        for input in [
            "\\textbf{Note: }This is text, \\emph{see }below.\n",
            "before\\emph{ inside} after\n",
            "before\\emph{ }after\n",
            "{\\textbf{\\emph{Note: }}}This is text.\n",
            "\\emph{see% comment\n}below\n",
        ] {
            assert_eq!(format_with_style(input, style).unwrap(), input, "{wrap:?}");
            check_format_invariants(input, style, LexConfig::default()).unwrap();
        }
    }

    let style = FormatStyle::default()
        .with_wrap(WrapMode::Reflow)
        .with_line_width(12);
    let input = "\\textbf{Note: }This follows.\n";
    assert_eq!(
        format_with_style(input, style).unwrap(),
        "\\textbf{Note:\n}This\nfollows.\n"
    );
    check_format_invariants(input, style, LexConfig::default()).unwrap();
}

#[test]
fn inline_prose_in_opaque_groups_keeps_delimiters_glued() {
    for wrap in [WrapMode::Sentence, WrapMode::Semantic] {
        for line_width in [20, 80, 100] {
            let style = FormatStyle::default()
                .with_wrap(wrap)
                .with_line_width(line_width);
            for command in ["\\textbf{Label}", "\\textbf{\\emph{Label}}"] {
                let text = format!("{command} {}Text.", "Text ".repeat(13));
                for input in [format!("{{{text}}}\n"), format!("{{\n  {text}\n}}\n")] {
                    assert_eq!(
                        format_with_style(&input, style).unwrap(),
                        input,
                        "{wrap:?}, width {line_width}"
                    );
                    check_format_invariants(&input, style, LexConfig::default()).unwrap();
                }
            }
        }
    }
}

#[test]
fn inline_prose_in_opaque_groups_preserves_comments_and_content() {
    for wrap in [
        WrapMode::Reflow,
        WrapMode::Stable,
        WrapMode::Sentence,
        WrapMode::Semantic,
    ] {
        for line_width in [20, 80] {
            let style = FormatStyle::default()
                .with_wrap(wrap)
                .with_line_width(line_width);
            for input in [
                "{\\textbf{% comment\nLabel} Text Text Text Text Text.}\n",
                "{\\textbf{Label% comment\n} Text Text Text Text Text.}\n",
                "{\\textbf{alpha beta % comment\ngamma delta} Text Text Text Text Text.}\n",
                "{\\textbf{alpha [beta] gamma delta epsilon} Text Text Text Text Text.}\n",
                "{\\footnote[1]{alpha beta gamma delta epsilon} Text Text Text Text Text.}\n",
                "{\\footnote{alpha beta gamma delta epsilon}{opaque} Text Text Text Text Text.}\n",
            ] {
                check_format_invariants(input, style, LexConfig::default()).unwrap_or_else(
                    |error| panic!("{input:?}, {wrap:?}, width {line_width}: {error}"),
                );
            }
        }
    }
}

#[test]
fn sentence_and_semantic_wrap_nested_arguments_are_idempotent() {
    for input in [
        "\\section[\\emph{alpha beta gamma delta epsilon}]{Title}\n",
        "\\section[\\emph{alpha beta\ngamma delta epsilon}]{Title}\n",
        "\\section[short, \\emph{alpha beta gamma delta epsilon}]{Title}\n",
        "\\foo{\\emph{alpha beta gamma delta epsilon}}\n",
        "\\caption{\\emph{alpha beta gamma delta epsilon}}\n",
        "\\section[\\emph{First sentence. Second sentence.}]{Title}\n",
        "\\foo{\\emph{First sentence. Second sentence.}}\n",
        "\\caption{\\emph{First sentence. Second sentence.}}\n",
        "\\section[\\emph{alpha beta % comment\ngamma delta epsilon}]{Title}\n",
        "\\foo{\\emph{alpha beta\n\ngamma delta epsilon}}\n",
        "\\caption{Before \\textbf{\\emph{alpha beta gamma delta epsilon}} after.}\n",
        "\\begin{tabular}{ll}\n\\emph{alpha beta gamma delta epsilon} & Title \\\\\n\\end{tabular}\n",
        "Before.\n\\section[\\emph{alpha beta gamma delta epsilon}]{Title}\nAfter.\n",
    ] {
        for line_width in [0, 20, 30, 80] {
            for wrap in [WrapMode::SentenceWrap, WrapMode::SemanticWrap] {
                let style = FormatStyle::default()
                    .with_wrap(wrap)
                    .with_line_width(line_width);
                check_format_invariants(input, style, LexConfig::default())
                    .unwrap_or_else(|e| panic!("{input:?}, {wrap:?}, width {line_width}: {e}"));
            }
        }
    }
}

#[test]
fn sentence_and_semantic_wrap_width_preserves_sentence_and_content_invariants() {
    for name in [
        "sentence_abbreviations",
        "sentence_ellipsis",
        "sentence_contextual_abbrev",
        "sentence_inline_math",
        "sentence_caption",
        "issue_163_sentence_citations",
    ] {
        let input = fs::read_to_string(fixture_path(name, "input.tex")).unwrap();
        for line_width in [0, 20, 80] {
            for wrap in [WrapMode::SentenceWrap, WrapMode::SemanticWrap] {
                let style = FormatStyle::default()
                    .with_wrap(wrap)
                    .with_line_width(line_width);
                check_format_invariants(&input, style, LexConfig::default())
                    .unwrap_or_else(|e| panic!("{name}, {wrap:?}, width {line_width}: {e}"));
            }
        }
    }
}

#[test]
fn semantic_wrap_counts_dtx_margins() {
    let input = "% Alpha beta gamma delta epsilon. Next.\n";
    let config = LexConfig::default().with_dtx(true);
    let style = FormatStyle::default()
        .with_wrap(WrapMode::SemanticWrap)
        .with_line_width(20);
    assert_eq!(
        format_with_style_flavored(input, style, config).unwrap(),
        "% Alpha beta gamma\n% delta epsilon.\n% Next.\n",
    );
    check_format_invariants(input, style, config).unwrap();
}

#[test]
fn semantic_wrap_table_cells_preserve_dtx_margins() {
    let config = LexConfig::default().with_dtx(true);
    for cell in [
        "\\emph{First sentence. Second sentence.}",
        "\\textbf{\\emph{First sentence. Second sentence.}}",
        "\\emph{First clause\n% second clause}",
    ] {
        let input =
            format!("% \\begin{{tabular}}{{ll}}\n% {cell} & Title \\\\\n% \\end{{tabular}}\n");
        for line_width in [0, 20, 80] {
            let style = FormatStyle::default()
                .with_wrap(WrapMode::SemanticWrap)
                .with_line_width(line_width);
            let formatted = format_with_style_flavored(&input, style, config).unwrap();
            assert!(
                formatted.lines().all(|line| line.starts_with('%')),
                "documentation escaped its margin at width {line_width}:\n{formatted}"
            );
            check_format_invariants(&input, style, config)
                .unwrap_or_else(|e| panic!("{input:?}, width {line_width}: {e}"));
        }
    }
}

#[test]
fn unlimited_line_width_keeps_semantic_and_authored_breaks() {
    let input = "Alpha beta\ngamma delta epsilon zeta eta theta. Next sentence.\n";
    let style = FormatStyle::default()
        .with_wrap(WrapMode::SemanticWrap)
        .with_line_width(0);
    assert_eq!(
        format_with_style(input, style).unwrap(),
        "Alpha beta\ngamma delta epsilon zeta eta theta.\nNext sentence.\n",
    );
    check_format_invariants(input, style, LexConfig::default()).unwrap();
}

#[test]
fn unlimited_line_width_reflows_without_a_width_limit() {
    let input = format!("{}\n{}\n", "alpha ".repeat(250), "beta ".repeat(250));
    let style = FormatStyle::default().with_line_width(0);
    let expected = format!(
        "{}\n",
        input.split_whitespace().collect::<Vec<_>>().join(" ")
    );
    assert_eq!(format_with_style(&input, style).unwrap(), expected);
    check_format_invariants(&input, style, LexConfig::default()).unwrap();
}

#[test]
fn unlimited_line_width_keeps_stable_authored_breaks() {
    let input = "Alpha  beta\ngamma delta epsilon zeta eta theta. Next sentence.\n";
    let style = FormatStyle::default()
        .with_wrap(WrapMode::Stable)
        .with_line_width(0);
    assert_eq!(
        format_with_style(input, style).unwrap(),
        "Alpha beta\ngamma delta epsilon zeta eta theta. Next sentence.\n",
    );
    check_format_invariants(input, style, LexConfig::default()).unwrap();

    let caption = "\\caption{Alpha beta\ngamma delta epsilon zeta eta theta.}\n";
    assert_eq!(
        format_with_style(caption, style).unwrap(),
        "\\caption{Alpha beta\n  gamma delta epsilon zeta eta theta.}\n",
    );
    check_format_invariants(caption, style, LexConfig::default()).unwrap();
}

#[test]
fn unlimited_line_width_keeps_structural_and_comment_breaks() {
    let input = "\\section{Alpha beta gamma delta epsilon}\n\\[a+b+c+d+e+f+g+h+i+j\\]\nAlpha beta % keep this comment\ngamma delta.\n\\begin{verbatim}\n  untouched  words\n\\end{verbatim}\n";
    let style = FormatStyle::default().with_line_width(0);
    let wide = style.with_line_width(1000);
    let narrow = style.with_line_width(20);
    let actual = format_with_style(input, style).unwrap();
    assert_eq!(actual, format_with_style(input, wide).unwrap());
    assert_ne!(actual, format_with_style(input, narrow).unwrap());
    assert!(actual.contains("% keep this comment\n"));
    assert!(actual.contains("\\begin{verbatim}\n  untouched  words\n\\end{verbatim}"));
    check_format_invariants(input, style, LexConfig::default()).unwrap();
}

#[test]
fn item_indent_selects_continuation_layout() {
    let input = "\\begin{itemize}\n\\item First sentence. Second sentence.\n\\end{itemize}\n";
    let cases = [
        (
            ItemIndent::Hang,
            "\\begin{itemize}\n  \\item First sentence.\n        Second sentence.\n\\end{itemize}\n",
        ),
        (
            ItemIndent::Indent,
            "\\begin{itemize}\n  \\item First sentence.\n    Second sentence.\n\\end{itemize}\n",
        ),
        (
            ItemIndent::None,
            "\\begin{itemize}\n  \\item First sentence.\n  Second sentence.\n\\end{itemize}\n",
        ),
    ];

    for (item_indent, expected) in cases {
        let style = FormatStyle::default()
            .with_item_indent(item_indent)
            .with_wrap(WrapMode::Sentence);
        let formatted = format_with_style(input, style).expect("format list");
        assert_eq!(formatted, expected, "item indent: {item_indent:?}");
        assert_eq!(
            format_with_style(&formatted, style).expect("reformat list"),
            formatted,
            "item indent must be idempotent: {item_indent:?}",
        );
    }
}

#[test]
fn tasks_layout_also_works_with_preserved_wrapping() {
    let style = FormatStyle::default().with_wrap(WrapMode::Preserve);
    assert_fixture("issue_259_tasks", style);
}

#[test]
fn tasks_obey_item_indent() {
    let input = "\\begin{tasks}(2)\\task*[Label] First line.\nSecond line.\n\\end{tasks}\n";
    for (item_indent, padding) in [
        (ItemIndent::Hang, "        "),
        (ItemIndent::Indent, "    "),
        (ItemIndent::None, "  "),
    ] {
        let style = FormatStyle::default()
            .with_item_indent(item_indent)
            .with_wrap(WrapMode::Preserve);
        let expected = format!(
            "\\begin{{tasks}}(2)\n  \\task*[Label] First line.\n{padding}Second line.\n\\end{{tasks}}\n"
        );
        assert_eq!(format_with_style(input, style).unwrap(), expected);
        assert_format_invariants_with_style(input, style);
    }
}

#[test]
fn tasks_preserve_unproved_column_arguments() {
    for body in ["(2", "(2)text", "\n(2)"] {
        let input = format!("\\begin{{tasks}}\n{body}\n\\task One\\task Two\n\\end{{tasks}}\n");
        assert_eq!(format(&input).unwrap(), input);
    }
}

#[test]
fn inline_lists_put_each_item_on_its_own_line() {
    for name in ["enumerate*", "itemize*", "description*"] {
        for wrap in [WrapMode::Preserve, WrapMode::Reflow, WrapMode::Sentence] {
            for options in ["", "[itemjoin={{; }}]"] {
                let input =
                    format!("\\begin{{{name}}}{options}\\item hello \\item world\\end{{{name}}}\n");
                let expected = format!(
                    "\\begin{{{name}}}{options}\n  \\item hello\n  \\item world\n\\end{{{name}}}\n"
                );
                let style = FormatStyle::default().with_wrap(wrap);
                assert_eq!(format_with_style(&input, style).unwrap(), expected);
                assert_format_invariants_with_style(&input, style);
            }
        }
    }
}

#[test]
fn inline_lists_preserve_glued_suffixes() {
    for name in ["enumerate*", "itemize*", "description*"] {
        for wrap in [
            WrapMode::Preserve,
            WrapMode::Reflow,
            WrapMode::Stable,
            WrapMode::Sentence,
            WrapMode::Semantic,
        ] {
            for suffix in [
                ". Thus",
                "\\emph{done}.",
                "{done}.",
                "$x$.",
                " after",
                "%\n. Thus",
            ] {
                let expected_suffix = if suffix == "%\n. Thus"
                    && matches!(wrap, WrapMode::Sentence | WrapMode::Semantic)
                {
                    "%\n.\nThus"
                } else {
                    suffix
                };
                let style = FormatStyle::default().with_wrap(wrap);
                for prefix in ["", "Before"] {
                    let input = format!(
                        "{prefix}\\begin{{{name}}}\n    \\item one thing; or \\item another thing\n\\end{{{name}}}{suffix}\n"
                    );
                    let expected = format!(
                        "{prefix}\\begin{{{name}}}\n  \\item one thing; or\n  \\item another thing\n\\end{{{name}}}{expected_suffix}\n"
                    );
                    assert_eq!(
                        format_with_style(&input, style).unwrap(),
                        expected,
                        "{name}, {wrap:?}, {suffix:?}, {prefix:?}",
                    );
                    assert_format_invariants_with_style(&input, style);
                }
            }
        }
    }
}

#[test]
fn cjk_sentence_boundaries() {
    for wrap in [
        WrapMode::Sentence,
        WrapMode::SentenceWrap,
        WrapMode::Semantic,
        WrapMode::SemanticWrap,
    ] {
        let style = FormatStyle::default().with_wrap(wrap).with_line_width(120);
        for (input, expected) in [
            (
                "関数 $f$ がある。このとき，$x$ は一意。\n",
                "関数 $f$ がある。\nこのとき，$x$ は一意。\n",
            ),
            (
                "「そうです。」本当！？ はい。次。\n",
                "「そうです。」\n本当！？\nはい。\n次。\n",
            ),
            (
                "$甲。乙$ \\verb|甲。乙| % 甲。乙\n",
                "$甲。乙$ \\verb|甲。乙| % 甲。乙\n",
            ),
            (
                "\\url{甲。乙} \\label{甲。乙}\n",
                "\\url{甲。乙} \\label{甲。乙}\n",
            ),
        ] {
            assert_eq!(
                format_with_style(input, style).unwrap(),
                expected,
                "{wrap:?}"
            );
            assert_format_invariants_with_style(input, style);
        }
    }
}

#[test]
fn cjk_sentence_breaks_respect_wrap_mode() {
    let input = "一。alpha beta gamma delta\n";
    for (wrap, expected) in [
        (WrapMode::Sentence, "一。\nalpha beta gamma delta\n"),
        (WrapMode::SentenceWrap, "一。\nalpha beta\ngamma delta\n"),
        (WrapMode::Reflow, "一。alpha beta\ngamma delta\n"),
        (WrapMode::Preserve, input),
    ] {
        let style = FormatStyle::default().with_wrap(wrap).with_line_width(12);
        assert_eq!(
            format_with_style(input, style).unwrap(),
            expected,
            "{wrap:?}"
        );
        assert_format_invariants_with_style(input, style);
    }
}

/// The `sentence`/`semantic` language profile is config-driven: the German profile
/// keeps `bzw.` from ending a sentence, while the default English profile does not
/// know it and splits there. User `no-break-abbreviations` merge on top of the
/// built-in list. Exercises the [`SentenceOptions`] plumbing the fixture table
/// (English default) cannot reach.
#[test]
fn sentence_wrap_language_and_user_abbreviations() {
    let style = FormatStyle::default()
        .with_wrap(WrapMode::Sentence)
        .with_line_width(80);
    let input = "Das ist eins bzw. zwei. Und drei.\n";

    // English (the default) does not know `bzw.`, so it ends a sentence there.
    let english = format_with_style_flavored_sentence(
        input,
        style,
        LatexFlavor::Document,
        SentenceOptions::default(),
    )
    .expect("format");
    assert_eq!(english, "Das ist eins bzw.\nzwei.\nUnd drei.\n");

    // The German profile suppresses the break after `bzw.`.
    let de = SentenceOptions::from_lang(Some("de"));
    let german = format_with_style_flavored_sentence(input, style, LatexFlavor::Document, de)
        .expect("format");
    assert_eq!(german, "Das ist eins bzw. zwei.\nUnd drei.\n");
    // Idempotent under the same options.
    assert_eq!(
        format_with_style_flavored_sentence(&german, style, LatexFlavor::Document, de)
            .expect("reformat"),
        german,
    );

    // A user `no-break-abbreviations` entry (the `default` bucket) suppresses a
    // break after an otherwise-unknown abbreviation (`foo.`).
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    map.insert("default".to_string(), vec!["foo.".to_string()]);
    let mut scratch = Vec::new();
    let opts = SentenceOptions::resolve(None, &map, &mut scratch);
    let user = format_with_style_flavored_sentence(
        "See foo. Then more here. Done.\n",
        style,
        LatexFlavor::Document,
        opts,
    )
    .expect("format");
    assert_eq!(user, "See foo. Then more here.\nDone.\n");
}

/// `WrapMode::Preserve` leaves authored intra-paragraph line breaks untouched -
/// the pre-reflow behavior - while the default `Reflow` joins them. This pins the
/// distinction and guards the fallback path the (not-yet-implemented) `Sentence`
/// and `Semantic` modes also take.
#[test]
fn preserve_keeps_author_breaks_while_reflow_joins() {
    let input = "one two\nthree four\n";
    let preserve = FormatStyle::default().with_wrap(WrapMode::Preserve);
    assert_eq!(
        format_with_style(input, preserve).expect("preserve formats"),
        "one two\nthree four\n",
        "preserve must keep authored line breaks"
    );
    assert_eq!(
        format(input).expect("reflow formats"),
        "one two three four\n",
        "default reflow must join the lines"
    );
}

#[test]
fn stable_preserves_an_equilibrium_break_that_reflow_removes() {
    // The soft target is `line_width - 15` (see `FormatStyle::stable_wrap_target`),
    // so a width of 40 targets column 25.
    let input = "Alpha beta gamma delta epsilon.\nZeta eta theta iota kappa lambda.\n";
    let stable = FormatStyle::default()
        .with_line_width(40)
        .with_wrap(WrapMode::Stable);
    assert_eq!(
        format_with_style(input, stable).expect("stable formats"),
        input,
        "an authored break at the soft target must remain stable"
    );

    let reflow = FormatStyle::default()
        .with_line_width(40)
        .with_wrap(WrapMode::Reflow);
    assert_ne!(
        format_with_style(input, reflow).expect("reflow formats"),
        input,
        "canonical reflow should not prefer the authored boundary"
    );
}

#[test]
fn wrapped_prose_argument_preserves_trailing_control_newline() {
    let style = FormatStyle::default().with_line_width(30);
    for input in [
        "\\caption{Alpha beta gamma delta epsilon\\\n}\n",
        "\\caption{Alpha beta gamma delta epsilon\\\n }\n",
    ] {
        check_format_invariants(input, style, LexConfig::default()).expect("format invariants");
        let formatted = format_with_style(input, style).expect("format caption");
        assert!(formatted.ends_with("\\\n}\n"), "{formatted:?}");
    }
}

#[test]
fn stable_prose_argument_keeps_citation_breaks_on_reformat() {
    let style = FormatStyle::default()
        .with_line_width(20)
        .with_wrap(WrapMode::Stable);
    let input = "\\title{\\cite{a,b} test tests testing here}\n";
    check_format_invariants(input, style, LexConfig::default()).expect("format invariants");
    let formatted = format_with_style(input, style).expect("format title");
    assert!(formatted.contains("a,\n"), "{formatted:?}");
}

#[test]
fn stable_prose_argument_counts_the_glued_suffix() {
    let style = FormatStyle::default().with_wrap(WrapMode::Stable);
    let input = concat!(
        "\\begin{figure}\n",
        "\\caption{A caption for the second figure on page two}\\label{fig:second_figure_on_page_two}\n",
        "\\end{figure}\n",
    );
    check_format_invariants(input, style, LexConfig::default()).expect("format invariants");
    let formatted = format_with_style(input, style).expect("format figure");
    assert!(
        formatted
            .lines()
            .all(|line| line.chars().count() <= style.line_width),
        "{formatted:?}"
    );
    assert!(formatted.contains(
        "\\caption{A caption for the second figure on page\n    two}\\label{fig:second_figure_on_page_two}"
    ));
}

#[test]
fn stable_repairs_overflow_locally_and_is_idempotent() {
    // Width 60 targets column 45 (`line_width - 15`).
    let input = "This stable opening line reaches the target today.\n\
This edited middle line is now much too long for the configured hard width here.\n\
This following boundary reaches the target safely today.\n";
    let style = FormatStyle::default()
        .with_line_width(60)
        .with_wrap(WrapMode::Stable);
    let formatted = format_with_style(input, style).expect("stable formats");
    assert!(
        formatted.starts_with("This stable opening line reaches the target today.\n"),
        "the preceding equilibrium boundary should remain fixed: {formatted:?}"
    );
    assert!(
        formatted.lines().all(|line| line.chars().count() <= 60),
        "stable wrapping must honor the hard width: {formatted:?}"
    );
    assert_eq!(
        format_with_style(&formatted, style).expect("reformat"),
        formatted,
        "stable wrapping must be idempotent"
    );
}

#[test]
fn stable_rebalances_only_unequilibrated_regions() {
    let input = "The opening line is already safely within the accepted range today.\n\
This edited middle line has become too long for the configured width here.\n\
while this following line can donate some nearby space today.\n\
Finally this boundary should remain exactly where it is.\n\n\
This second opening line is also an acceptable stable anchor today.\n\
A shortened line now needs a few more nearby words.\n\
from this following line which has enough content to share with it today.\n\
The final short line remains a valid paragraph ending.\n";
    let expected = "The opening line is already safely within the accepted range today.\n\
This edited middle line has become too long for the configured width\n\
here. while this following line can donate some nearby space today.\n\
Finally this boundary should remain exactly where it is.\n\n\
This second opening line is also an acceptable stable anchor today.\n\
A shortened line now needs a few more nearby words. from\n\
this following line which has enough content to share with it today.\n\
The final short line remains a valid paragraph ending.\n";
    // Width 70 targets column 55 (`line_width - 15`).
    let style = FormatStyle::default()
        .with_line_width(70)
        .with_wrap(WrapMode::Stable);
    let formatted = format_with_style(input, style).expect("stable formats");
    assert_eq!(formatted, expected);
    assert_eq!(
        format_with_style(&formatted, style).expect("reformat"),
        formatted
    );
}

/// Stable wrapping claims idempotence. The cost model is idempotent by
/// construction (a solver output `b` is the unique global lex-min once fed back
/// as the `preferred` set), so the only residual risk is parse-stability: that
/// the reformatted text re-lexes to the same atoms and run segmentation. This
/// fuzzes that empirically over many pseudo-random prose paragraphs, widths, and
/// authored-break placements, asserting `fmt(fmt(x)) == fmt(x)`, the hard-width
/// bound (modulo unbreakable long words), and losslessness of the output.
#[test]
fn stable_wrapping_is_idempotent_over_random_prose() {
    // A tiny deterministic LCG (Numerical Recipes constants) - no dev-dep on a
    // PRNG crate, and reproducible across platforms/runs.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 16
        }
        fn below(&mut self, bound: usize) -> usize {
            (self.next() as usize) % bound.max(1)
        }
    }

    // Build a paragraph of random words separated by a space or a newline, with a
    // sprinkling of blank-line paragraph breaks. Words are lowercase-letter runs so
    // they never re-lex into something exotic (no commands, math, or comments).
    fn random_prose(rng: &mut Lcg) -> String {
        let mut out = String::new();
        let paragraphs = 1 + rng.below(3);
        for p in 0..paragraphs {
            if p > 0 {
                out.push_str("\n\n");
            }
            let words = 4 + rng.below(40);
            for w in 0..words {
                if w > 0 {
                    // Roughly one in three gaps is an authored newline.
                    out.push(if rng.below(3) == 0 { '\n' } else { ' ' });
                }
                // Mostly short words, but ~1 in 16 is a long unbreakable run that
                // exceeds even the narrowest tested width (24), so the hard-width
                // assertion's `widest_word > line_width` escape hatch is actually
                // exercised rather than dead for this corpus.
                let len = if rng.below(16) == 0 {
                    25 + rng.below(20)
                } else {
                    1 + rng.below(12)
                };
                for _ in 0..len {
                    out.push((b'a' + rng.below(26) as u8) as char);
                }
            }
        }
        out.push('\n');
        out
    }

    let mut rng = Lcg(0x1234_5678_9abc_def0);
    for case in 0..400 {
        let input = random_prose(&mut rng);
        // Vary the hard width; the soft target rides along at `width - 15`.
        for &line_width in &[24usize, 40, 60, 72, 90] {
            let style = FormatStyle::default()
                .with_line_width(line_width)
                .with_wrap(WrapMode::Stable);
            let once = format_with_style(&input, style)
                .unwrap_or_else(|e| panic!("case {case} @ {line_width}: format failed: {e:?}"));
            let twice = format_with_style(&once, style)
                .unwrap_or_else(|e| panic!("case {case} @ {line_width}: reformat failed: {e:?}"));
            assert_eq!(
                twice, once,
                "stable wrap not idempotent (case {case} @ width {line_width})\ninput:  {input:?}\nonce:   {once:?}\ntwice:  {twice:?}"
            );

            // Hard width holds except where a single unbreakable word exceeds it.
            for line in once.lines() {
                let cols = line.chars().count();
                let widest_word = line
                    .split_whitespace()
                    .map(|w| w.chars().count())
                    .max()
                    .unwrap_or(0);
                assert!(
                    cols <= line_width || widest_word > line_width,
                    "line over hard width with a breakable layout (case {case} @ {line_width}): {line:?}"
                );
            }

            // The output is a clean, lossless document.
            assert!(
                parse(&once).errors().is_empty(),
                "stable output should parse cleanly (case {case} @ {line_width}): {once:?}"
            );
            assert_eq!(
                reconstruct(&once),
                once,
                "stable output should round-trip losslessly (case {case} @ {line_width})"
            );
        }
    }
}

/// Stable wrapping over a `.dtx` documentation-prose block: the `% ` margin
/// runs through the [`Ir::margin_prefix`] path (`continuation_col` accounts for
/// the prefix), which the plain-prose stable tests never exercise. Every emitted
/// line must honor the hard width including the margin, the output must round-trip
/// losslessly under the docstrip config, and stable wrapping must be idempotent.
#[test]
fn stable_wraps_dtx_doc_prose_within_the_margin() {
    let input = "% This documentation paragraph is authored on one long line that clearly overflows.\n\
% A second authored line that also runs well past the configured hard width here.\n";
    let style = FormatStyle::default()
        .with_line_width(50)
        .with_wrap(WrapMode::Stable);
    let formatted = format_with_style_flavored(input, style, dtx_config()).expect("stable dtx");

    // The margin counts toward the width: every wrapped `% ` line stays within 50.
    assert!(
        formatted.lines().all(|line| line.chars().count() <= 50),
        "stable dtx wrapping must honor the hard width including the margin: {formatted:?}"
    );
    // Every line keeps its documentation margin (trivia-only change).
    assert!(
        formatted.lines().all(|line| line.starts_with('%')),
        "stable dtx wrapping must preserve the `%` margin on every line: {formatted:?}"
    );
    // Clean, lossless round-trip under the docstrip config.
    let reparsed = parse_with_flavor(&formatted, dtx_config());
    assert!(
        reparsed.errors().is_empty(),
        "stable dtx output must parse cleanly: {formatted:?}"
    );
    assert_eq!(
        reparsed.syntax().to_string(),
        formatted,
        "stable dtx output must round-trip losslessly"
    );
    // Idempotent under the same config + style.
    assert_eq!(
        format_with_style_flavored(&formatted, style, dtx_config()).expect("reformat"),
        formatted,
        "stable dtx wrapping must be idempotent"
    );
}

/// A collapsible, inline-flagged command (the cite family) formats identically
/// regardless of how the author broke its key list across source lines: the same
/// meaning must yield the same output (determinism). The single-line form is the
/// canonical result both converge on.
#[test]
fn cite_key_list_layout_is_deterministic() {
    let one_line =
        "Something \\citep{koslinski2023comparative, srivastava2025amino} were selected.\n";
    let multi_line = "Something\n\\citep{\n  koslinski2023comparative,\n  srivastava2025amino\n}\nwere selected.\n";

    let from_one = format(one_line).expect("one-line formats");
    let from_multi = format(multi_line).expect("multi-line formats");
    assert_eq!(
        from_one, from_multi,
        "cite key-list layout must not depend on the authored source line breaks"
    );

    let long_spaced = "See \\citep{anderson2020longitudinal, bernstein2021comparative, chen2022replication} for details.\n";
    let long_glued = "See \\citep{anderson2020longitudinal,bernstein2021comparative,chen2022replication} for details.\n";
    let from_spaced = format(long_spaced).expect("spaced long list formats");
    let from_glued = format(long_glued).expect("glued long list formats");
    assert_eq!(
        from_spaced, from_glued,
        "insignificant whitespace at cite separators must not steer wrapping"
    );
    assert!(
        from_spaced
            .lines()
            .all(|line| line.chars().count() <= FormatStyle::default().line_width),
        "a segmentable cite list must not overflow the configured width"
    );
    assert_format_invariants(long_spaced);
    assert_format_invariants(long_glued);

    let stable = FormatStyle::default().with_wrap(WrapMode::Stable);
    let stable_out = format_with_style(long_glued, stable).expect("stable long list formats");
    assert!(
        stable_out
            .lines()
            .all(|line| line.chars().count() <= stable.line_width),
        "stable wrapping must also repair a segmentable cite overflow"
    );
    assert_format_invariants_with_style(long_glued, stable);
}

#[test]
fn label_and_reference_keys_do_not_wrap() {
    let key = "sec:a long label key with several spaces";
    for name in [
        "label",
        "ref",
        "eqref",
        "cref",
        "Cref",
        "autoref",
        "nameref",
        "pageref",
        "vref",
        "Vref",
        "labelcref",
        "cpageref",
    ] {
        let argument = if matches!(name, "cref" | "Cref" | "labelcref" | "cpageref") {
            format!("{key},sec:another long label key")
        } else {
            key.to_string()
        };
        let command = format!("\\{name}{{{argument}}}");
        let input = format!("See {command}.\n");
        let style = FormatStyle::default().with_line_width(24);
        let output = format_with_style(&input, style).unwrap();
        assert!(
            output.contains(&command),
            "\\{name} split its key: {output}"
        );
        assert_format_invariants_with_style(&input, style);
    }

    for name in ["crefrange", "Crefrange"] {
        let command = format!("\\{name}{{{key}}}{{sec:another long label key}}");
        let input = format!("See {command}.\n");
        let style = FormatStyle::default().with_line_width(24);
        let output = format_with_style(&input, style).unwrap();
        assert!(
            output.contains(&command),
            "\\{name} split its keys: {output}"
        );
        assert_format_invariants_with_style(&input, style);
    }
}

#[test]
fn wrapped_literal_keys_join_without_changing_spaces_or_commas() {
    let inline = "See \\cref{sec:a long key,sec:another  long key}.\n";
    let wrapped = "See \\cref{sec:a long\n    key,sec:another  long\n  key}.\n";
    let style = FormatStyle::default().with_line_width(24);
    let output = format_with_style(inline, style).unwrap();
    assert!(output.contains("\\cref{sec:a long key,sec:another  long key}"));
    assert_eq!(format_with_style(wrapped, style).unwrap(), output);
    assert_format_invariants_with_style(wrapped, style);
}

#[test]
fn identifier_comments_and_nested_syntax_retain_their_contents() {
    let style = FormatStyle::default().with_line_width(24);
    for key in [
        "a long key % keep this comment\n  and its continuation",
        "a long key\n\nwith a blank line",
        "a long key {with nested words that overflow} suffix",
        "a long key \\custom{with nested\n  whitespace-sensitive words}",
        " a  long  key with surrounding spaces ",
    ] {
        let command = format!("\\ref{{{key}}}");
        let input = format!("See {command}.\n");
        let output = format_with_style(&input, style).unwrap();
        assert!(output.contains(&command), "identifier changed: {output}");
        assert_format_invariants_with_style(&input, style);
    }
}

#[test]
fn identifier_layout_respects_signature_slots_and_overrides() {
    let style = FormatStyle::default().with_line_width(24);
    for input in [
        "See \\ref{a long label key}{an ordinary group with many words}.\n",
        "\\renewcommand{\\ref}[1]{#1}\nSee \\ref{an ordinary group with many words}.\n",
    ] {
        let output = format_with_style(input, style).unwrap();
        assert!(
            !output.contains("{an ordinary group with many words}"),
            "generic argument should still wrap: {output}"
        );
        assert_format_invariants_with_style(input, style);
    }
}

/// Preserve glued brace boundaries. Under normal catcodes a newline after
/// the opening brace can produce a space token and alter horizontal output
/// (issue #57). The group's remaining lines still indent normally.
#[test]
fn glued_brace_opener_keeps_first_body_token_on_its_line() {
    // `Preserve` keeps `\def\x{` on one line so the assertion isolates the
    // opener boundary from paragraph reflow (which would split `\def` and `\x`).
    let style = FormatStyle::default().with_wrap(WrapMode::Preserve);

    let glued = "\\def\\x{\\aaa\\bbb\n\\ccc}\n";
    assert_eq!(
        format_with_style_flavored(glued, style, LatexFlavor::Package).expect("formats"),
        "\\def\\x{\\aaa\\bbb\n  \\ccc}\n",
        "a glued opener must not gain a break (and space token) after `{{`"
    );

    // Whitespace already after the opener is TeX-identical to a newline, so the
    // Allman break stands.
    let spaced = "\\def\\x{ \\aaa\\bbb\n\\ccc}\n";
    assert_eq!(
        format_with_style_flavored(spaced, style, LatexFlavor::Package).expect("formats"),
        "\\def\\x{\n  \\aaa\\bbb\n  \\ccc}\n",
        "whitespace after the opener keeps the Allman break"
    );
}

/// The `\begin` argument glue is driven by the scanned signature, not the name: the
/// *same* `\begin{thm}\n{x}` glues only when the document defines `thm`'s arity.
/// Without the definition `thm` is unknown to both the document and the built-in DB,
/// so nothing claims `{x}` as an argument and it is body - indented with the body,
/// not stranded at the `\begin` column.
#[test]
fn user_definition_drives_begin_argument_glue() {
    let style = FormatStyle::default().with_wrap(WrapMode::Preserve);
    let undefined = "\\begin{thm}\n{x}\nbody\n\\end{thm}\n";
    assert_eq!(
        format_with_style(undefined, style).expect("formats"),
        "\\begin{thm}\n  {x}\n  body\n\\end{thm}\n",
        "an undefined environment must not glue its argument"
    );

    let defined = format!("\\newenvironment{{thm}}[1]{{a}}{{b}}\n{undefined}");
    assert_eq!(
        format_with_style(&defined, style).expect("formats"),
        "\\newenvironment{thm}[1]{a}{b}\n\\begin{thm}{x}\n  body\n\\end{thm}\n",
        "defining thm's arity must glue the argument onto \\begin"
    );
}

/// A user-defined catcode-othering command (`\@makeother\$`) makes its argument a
/// protected verbatim region: the formatter must leave the body's literal `$`, `_`,
/// and interior spacing exactly as authored, and the result must be idempotent.
#[test]
fn user_verbatim_command_body_is_protected() {
    let input = "\\newcommand\\shellcmd[1]{\\@makeother\\$#1}\n\\shellcmd{a_$b$  c}\n";
    let formatted = format(input).expect("formats");
    assert!(
        formatted.contains("\\shellcmd{a_$b$  c}"),
        "verbatim body must pass through unaltered: {formatted:?}"
    );
    assert_format_invariants(input);
}

/// A user-defined catcode-othering *environment* (`\@makeother\$` in its begin-code)
/// makes its `\begin...\end` body a protected verbatim region: the formatter must leave
/// the body's literal `$`, `_`, comment, and interior spacing exactly as authored, and
/// the result must be idempotent. The environment analog of
/// [`user_verbatim_command_body_is_protected`].
#[test]
fn user_verbatim_environment_body_is_protected() {
    let input = "\\newenvironment{shellenv}{\\@makeother\\$}{}\n\\begin{shellenv}\na_$b$  c % literal\n\\end{shellenv}\n";
    let formatted = format(input).expect("formats");
    assert!(
        formatted.contains("a_$b$  c % literal"),
        "verbatim body must pass through unaltered: {formatted:?}"
    );
    assert_format_invariants(input);
}

#[test]
fn lilypond_preserves_score_layout() {
    let input = include_str!("../../badness-parser/tests/corpus/verbatim_lilypond.tex");
    assert_eq!(format(input).expect("formats"), input);
    assert_format_invariants(input);
}

#[test]
fn xparse_verbatim_body_is_protected() {
    let input = include_str!("../../badness-parser/tests/corpus/xparse_verbatim_body.tex");
    let formatted = format(input).expect("formats");
    let body = input.split_once("[code only]").unwrap().1;
    assert!(formatted.ends_with(body), "{formatted}");
    insta::assert_snapshot!(formatted);
    assert_format_invariants(input);
}

/// Environments carrying the `noIndent` signature flag (`document`) keep their body
/// flush against the surrounding indentation, while environments nested inside them
/// still indent normally. This pins the convention that `\begin{document}` content
/// sits at the margin.
#[test]
fn no_indent_environment_keeps_body_flush() {
    let input = "\\begin{document}\nHello.\n\n\\begin{itemize}\n\\item one\n\\end{itemize}\n\\end{document}\n";
    assert_eq!(
        format(input).expect("formats"),
        "\\begin{document}\nHello.\n\n\\begin{itemize}\n  \\item one\n\\end{itemize}\n\\end{document}\n",
        "document body must stay flush while nested itemize indents"
    );
}

/// A document-level environment starts at the margin even when the first source
/// line carries indentation. Its body still uses the configured indent width.
#[test]
fn root_environment_drops_leading_indentation() {
    let input = "\t\\begin{equation}\n               \\label{a}\n    a = b\n\\end{equation}\n";
    let style = FormatStyle::default()
        .with_wrap(WrapMode::Preserve)
        .with_math_wrap(MathWrap::Preserve)
        .with_indent_width(4);
    let expected = "\\begin{equation}\n    \\label{a}\n    a = b\n\\end{equation}\n";

    assert_eq!(format_with_style(input, style).expect("formats"), expected);
    assert_format_invariants_with_style(input, style);
}

/// The appendix-package `appendix` environment shares `document`'s `noIndent`
/// flag: it is a sectioning-level container whose body is whole sections, so it
/// sits flush against the surrounding indentation rather than nesting a level.
/// Sections inside it stay at the margin, while a genuinely nested block still
/// indents normally.
#[test]
fn appendix_environment_keeps_body_flush() {
    let input = "\\begin{appendix}\n\\section{Proofs}\nText.\n\\end{appendix}\n";
    assert_eq!(
        format(input).expect("formats"),
        "\\begin{appendix}\n\\section{Proofs}\n\nText.\n\\end{appendix}\n",
        "appendix body must stay flush like document"
    );
    assert_format_invariants(input);
}

#[test]
fn format_rejects_unparseable_input() {
    // A stray closing brace yields a parser diagnostic; the formatter refuses it
    // rather than reshaping around an error.
    let input = "}";
    assert!(!parse(input).errors().is_empty(), "expected a parse error");
    assert!(
        format(input).is_err(),
        "formatter should refuse error input"
    );
}

#[test]
fn format_node_reports_the_first_error_token() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(SyntaxKind::ROOT.into());
    builder.start_node(SyntaxKind::PARAGRAPH.into());
    builder.token(SyntaxKind::ERROR.into(), "first");
    builder.finish_node();
    builder.token(SyntaxKind::ERROR.into(), "second");
    builder.finish_node();

    let root = SyntaxNode::new_root(builder.finish());
    assert_eq!(
        format_node(&root, FormatStyle::default()),
        Err(FormatError::UnsupportedConstruct {
            kind: SyntaxKind::ERROR,
            snippet: "first".into(),
        })
    );
}

#[test]
fn format_output_snapshot() {
    // A deliberately messy document - trailing whitespace, runs of blank lines,
    // and no final newline - snapshotted so future rule changes surface as a
    // visible diff. Under the default `Reflow`, the two short prose lines also
    // join into one.
    let input = "\\section{Intro}   \n\n\n\nSome text with trailing space   \nmore text.";
    insta::assert_snapshot!(format(input).expect("formats"));
}

/// Range formatting lays out a single top-level block at its real (indent-0)
/// context: the formatted fragment equals that block's source formatted
/// standalone, and-being a mid-document fragment-it carries no forced trailing
/// newline.
#[test]
fn range_format_block_equals_standalone_without_trailing_newline() {
    let style = FormatStyle::default();
    let input = "first    paragraph.\n\nsecond    paragraph.\n";
    let root = parse(input).syntax();
    let first = root.children().next().expect("a first top-level block");
    let r = first.text_range();

    let fragment =
        format_node_range_with_signatures(&root, style, &SignatureDb::default(), r).unwrap();

    let slice = &input[usize::from(r.start())..usize::from(r.end())];
    let standalone = format_with_style(slice, style).unwrap();
    assert_eq!(fragment, standalone.trim_end_matches('\n'));
    assert!(
        !fragment.ends_with('\n'),
        "fragment must not force a newline"
    );
    assert_eq!(fragment, "first paragraph.");
}

/// Range formatting a multi-line environment block reindents its body at the
/// real indent-0 context, matching a standalone format of the same source and
/// carrying no forced trailing newline.
#[test]
fn range_format_multiline_environment_block() {
    let style = FormatStyle::default();
    let input =
        "\\begin{itemize}\n\\item one\n\\item two\n\\end{itemize}\n\nsecond    paragraph.\n";
    let root = parse(input).syntax();
    let env = root.children().next().expect("the environment block");
    let r = env.text_range();

    let fragment =
        format_node_range_with_signatures(&root, style, &SignatureDb::default(), r).unwrap();

    let slice = &input[usize::from(r.start())..usize::from(r.end())];
    let standalone = format_with_style(slice, style).unwrap();
    assert_eq!(fragment, standalone.trim_end_matches('\n'));
    assert!(fragment.starts_with("\\begin{itemize}"));
    assert!(fragment.ends_with("\\end{itemize}"));
    assert!(
        fragment.contains('\n'),
        "a multi-line block stays multi-line"
    );
}

/// The canonical `document` environment is a transparent range-formatting
/// container: its body sits at root indentation, so a direct body block can be
/// lowered without also emitting sibling blocks from the document body.
#[test]
fn range_format_document_body_block_excludes_siblings() {
    let style = FormatStyle::default();
    let input = concat!(
        "\\begin{document}\n\n",
        "\\begin{frame}\nUnselected    text.\n\\end{frame}\n\n",
        "Selected    paragraph.\n\n",
        "\\end{document}\n",
    );
    let root = parse(input).syntax();
    let selected = root
        .descendants()
        .find(|node| {
            node.kind() == SyntaxKind::PARAGRAPH && node.text().to_string().contains("Selected")
        })
        .expect("the selected paragraph");

    let start = selected.text_range().start();
    let replacement = format_node_selection(
        &root,
        style,
        &SignatureDb::default(),
        TextRange::new(start, start + TextSize::new(1)),
        SentenceOptions::default(),
    )
    .expect("formats")
    .expect("selection touches a paragraph");

    assert_eq!(replacement.range, selected.text_range());
    assert_eq!(replacement.text, "Selected paragraph.");

    let frame = root
        .descendants()
        .find(|node| {
            node.kind() == SyntaxKind::ENVIRONMENT
                && node.text().to_string().starts_with("\\begin{frame}")
        })
        .expect("the sibling frame");
    let fragment = format_node_range_with_signatures(
        &root,
        style,
        &SignatureDb::default(),
        frame.text_range(),
    )
    .expect("formats");
    assert_eq!(fragment, "\\begin{frame}\n  Unselected text.\n\\end{frame}");
}

// --- Line endings -----------------------------------------------------------
//
// The formatter's printer always builds output with `\n`; `LineEnding` decides
// how those breaks - and any carried through from a protected region - are
// spelled. `Auto` (the default) keeps what the source used, so formatting never
// rewrites a file's line endings behind the author's back.

/// A document with no bare LF outside a CRLF pair.
fn assert_all_crlf(text: &str) {
    assert!(text.contains("\r\n"), "expected CRLF output, got {text:?}");
    assert!(
        !text.replace("\r\n", "").contains('\n'),
        "expected no bare LF, got {text:?}"
    );
}

#[test]
fn crlf_input_keeps_crlf_under_auto() {
    let input = "\\section{One}\r\n\r\nsome    text\r\n";
    let out = format(input).expect("formats");
    assert_all_crlf(&out);
    assert_eq!(out, "\\section{One}\r\n\r\nsome text\r\n");
}

#[test]
fn lf_input_stays_lf_under_auto() {
    let out = format("\\section{One}\n\nsome    text\n").expect("formats");
    assert!(!out.contains('\r'), "auto must not invent a CR: {out:?}");
}

#[test]
fn line_ending_lf_normalizes_crlf() {
    let style = FormatStyle::default().with_line_ending(LineEnding::Lf);
    let out = format_with_style("a\r\n\r\nb\r\n", style).expect("formats");
    assert_eq!(out, "a\n\nb\n");
}

#[test]
fn line_ending_crlf_converts_lf() {
    let style = FormatStyle::default().with_line_ending(LineEnding::Crlf);
    let out = format_with_style("a\n\nb\n", style).expect("formats");
    assert_eq!(out, "a\r\n\r\nb\r\n");
    assert_all_crlf(&out);
}

/// A verbatim body is emitted from source token text, so before `LineEnding`
/// existed a CRLF document came out with CRLF inside the protected region and LF
/// everywhere else. The conversion is document-wide precisely to close that gap.
#[test]
fn protected_regions_follow_the_document_ending() {
    let input = "text\r\n\\begin{verbatim}\r\n  raw   line\r\n\\end{verbatim}\r\n";

    let auto = format(input).expect("formats");
    assert_all_crlf(&auto);
    assert!(auto.contains("  raw   line"), "verbatim body is preserved");

    let lf = format_with_style(
        input,
        FormatStyle::default().with_line_ending(LineEnding::Lf),
    )
    .expect("formats");
    assert!(
        !lf.contains('\r'),
        "lf must reach into verbatim too: {lf:?}"
    );
    assert!(lf.contains("  raw   line"), "verbatim body is preserved");
}

#[test]
fn crlf_output_is_idempotent() {
    for style in [
        FormatStyle::default(),
        FormatStyle::default().with_line_ending(LineEnding::Crlf),
        FormatStyle::default().with_line_ending(LineEnding::Lf),
    ] {
        let input = "\\begin{itemize}\r\n\\item one\r\n\\item two\r\n\\end{itemize}\r\n";
        let once = format_with_style(input, style).expect("formats");
        let twice = format_with_style(&once, style).expect("re-formats");
        assert_eq!(once, twice, "not idempotent for {:?}", style.line_ending);
    }
}

/// A range fragment is spliced into the surrounding document, so it must carry
/// the document's endings - including when the selected block holds no line
/// break of its own and could not answer on its own.
#[test]
fn range_format_fragment_follows_the_document_ending() {
    let style = FormatStyle::default();
    let input = "first    paragraph.\r\n\r\nsecond    paragraph.\r\n";
    let root = parse(input).syntax();
    let second = root.children().nth(1).expect("a second top-level block");

    let fragment = format_node_range_with_signatures(
        &root,
        style,
        &SignatureDb::default(),
        second.text_range(),
    )
    .expect("formats");
    assert_eq!(fragment, "second paragraph.");

    let env = "\\begin{itemize}\r\n\\item one\r\n\\end{itemize}\r\n";
    let root = parse(env).syntax();
    let block = root.children().next().expect("the environment block");
    let fragment = format_node_range_with_signatures(
        &root,
        style,
        &SignatureDb::default(),
        block.text_range(),
    )
    .expect("formats");
    assert_all_crlf(&fragment);
}

#[test]
fn native_line_ending_matches_the_platform() {
    let style = FormatStyle::default().with_line_ending(LineEnding::Native);
    let out = format_with_style("a\n\nb\n", style).expect("formats");
    if cfg!(windows) {
        assert_all_crlf(&out);
    } else {
        assert!(!out.contains('\r'));
    }
}

#[test]
fn detect_reads_the_first_line_break() {
    assert_eq!(LineEnding::detect("a\r\nb\n"), LineEnding::Crlf);
    assert_eq!(LineEnding::detect("a\nb\r\n"), LineEnding::Lf);
    assert_eq!(LineEnding::detect("no break at all"), LineEnding::Lf);
    assert_eq!(LineEnding::detect("\nleading"), LineEnding::Lf);
}

// --- environment aliases (issue #109) ---------------------------------------

/// The issue-#109 shape, with the definitions the alias is inferred from.
const ALIAS_DOC: &str = concat!(
    "\\newcommand{\\bea}{\\begin{eqnarray}}\n",
    "\\newcommand{\\eea}{\\end{eqnarray}}\n",
    "\\bea a&=&b \\\\ &=&c \\eea\n"
);

#[test]
fn env_alias_formats_like_the_spelled_out_environment() {
    // The whole point of the feature: `\bea ... \eea` must lay out exactly as
    // `\begin{eqnarray} ... \end{eqnarray}` does, delimiters aside.
    let aliased = format(ALIAS_DOC).expect("formats");
    let spelled = format("\\begin{eqnarray} a&=&b \\\\ &=&c \\end{eqnarray}\n").expect("formats");
    let body = |s: &str| {
        s.lines()
            .filter(|l| !l.starts_with("\\newcommand") && !l.trim().is_empty())
            .skip(1)
            .take_while(|l| !l.starts_with("\\eea") && !l.starts_with("\\end{"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(body(&aliased), body(&spelled));
    assert!(body(&aliased).contains("a & = & b"), "math spacing applies");
}

#[test]
fn env_alias_survives_formatting() {
    // The pass-1/pass-2 fixed point. The detector reads the CST rather than the
    // body's source text precisely so a reformat cannot change what is detected;
    // if it could, the second `format` would see no alias and undo the layout.
    let once = format(ALIAS_DOC).expect("formats");
    let twice = format(&once).expect("formats");
    assert_eq!(
        once, twice,
        "alias detection must be stable across a reformat"
    );
    // And a re-spaced definition body still detects.
    let respaced = format("\\newcommand{\\bea}{ \\begin{eqnarray} }\n\\newcommand{\\eea}{\\end{eqnarray}}\n\\bea a&=&b \\eea\n")
        .expect("formats");
    assert!(
        respaced.contains("a & = & b"),
        "trivia in the body must not matter"
    );
}

#[test]
fn keyval_closer_reuses_trailing_control_newline() {
    for input in [
        "\\hypersetup{pdftitle=\\texorpdfstring{Title% comment\n}{Title}\\\n }\n",
        "\\pgfkeys{% comment\nfoo bar=\\\n}\n",
    ] {
        let once = format(input).expect("formats");
        assert!(once.ends_with("\\\n}\n"), "{once:?}");
        assert_eq!(format(&once).expect("reformats"), once);
    }
}

#[test]
fn keyval_fallback_preserves_blank_lines_at_either_edge() {
    let entry = "my key/.style={draw% comment\n},other key/.style={fill}";
    for (leading, trailing) in [("\n\n", "\n"), ("\n", "\n\n")] {
        let input = format!("\\pgfkeys{{{leading}{entry}{trailing}}}\n");
        let once = format(&input).expect("formats");
        assert!(
            once.starts_with(&format!("\\pgfkeys{{{leading}")),
            "{once:?}"
        );
        assert!(once.ends_with(&format!("{trailing}}}\n")), "{once:?}");
        assert_eq!(format(&once).expect("reformats"), once);
    }
}

#[test]
fn trailing_control_newline_reuses_environment_frame_under_reflow() {
    for (input, expected) in [
        (
            "\\begin{center}\ntext\\\n\\end{center}\n",
            "\\begin{center}\n  text\\\n\\end{center}\n",
        ),
        (
            "\\begin{center}\r\ntext\\\r\n\\end{center}\r\n",
            "\\begin{center}\r\n  text\\\r\n\\end{center}\r\n",
        ),
    ] {
        let once = format(input).expect("formats");
        assert_eq!(once, expected);
        assert_eq!(format(&once).expect("reformats"), once);
    }
}

#[test]
fn trailing_control_crlf_remains_aligned() {
    let input = concat!(
        "\\def\\beaa{\\begin{eqnarray*}}\r\n",
        "\\def\\eeaa{\\end{eqnarray*}}\r\n",
        "\\beaa\r\n",
        "a&=&b\\\\\r\n",
        "&&c\\\r\n",
        "\\eeaa\r\n",
    );
    let expected = concat!(
        "\\def\\beaa{\\begin{eqnarray*}}\r\n",
        "\\def\\eeaa{\\end{eqnarray*}}\r\n",
        "\\beaa\r\n",
        "  a & = & b  \\\\\r\n",
        "    &   & c\\\r\n",
        "\\eeaa\r\n",
    );

    let once = format(input).expect("formats");
    assert_eq!(once, expected);
    assert_eq!(format(&once).expect("reformats"), once);
}

#[test]
fn a_literal_begin_does_not_inherit_the_alias_target() {
    // An alias names a *command*. A literal `\begin{bi}` in a file that also
    // defines `\bi` as an alias for `itemize` is an unrelated environment that
    // happens to spell the same word, so it must lay out like any environment the
    // signature DB cannot name - one paragraph, `\item`s left where they are.
    let defs = "\\newcommand{\\bi}{\\begin{itemize}}\n\\newcommand{\\ei}{\\end{itemize}}\n";
    let literal = format(&format!(
        "{defs}\\begin{{bi}}\n\\item aaa\n\\item bbb\n\\end{{bi}}\n"
    ))
    .expect("formats");
    assert!(
        literal.contains("\\item aaa \\item bbb"),
        "a literal `\\begin{{bi}}` must not pick up itemize's list layout, got:\n{literal}"
    );
    // While the alias delimiters themselves still do.
    let aliased = format(&format!("{defs}\\bi\n\\item aaa\n\\item bbb\n\\ei\n")).expect("formats");
    assert!(
        aliased.contains("  \\item aaa\n  \\item bbb"),
        "the alias itself still lays out as itemize, got:\n{aliased}"
    );
}

#[test]
fn env_alias_resolves_with_no_external_signatures() {
    // `format` passes an empty external `SignatureDb`, which is the dprint/wasm
    // plugin's path. The alias must resolve from the document's own scan alone,
    // or the plugin would become a second sanctioned divergence from `badness
    // format` (AGENTS.md allows exactly one).
    let out = format(ALIAS_DOC).expect("formats");
    assert!(out.contains("a & = & b"));
}

// ---------------------------------------------------------------------------
// Comment directives (`% badness-format ...`, `% badness ...`)
// ---------------------------------------------------------------------------

/// A table the formatter demonstrably rewrites when left to itself, so every
/// test below distinguishes "suppressed" from "happened to already be canonical".
const HAND_ALIGNED: &str =
    "\\begin{tabular}{ll}\n  a   &   b \\\\\n  ccc &   d \\\\\n\\end{tabular}\n";

#[test]
fn skip_environments_preserves_nested_math() {
    let names = ["aligned".to_owned()];
    let mut options = LatexFormatOptions::default();
    options.skip_environments = &names;
    let protected = "\\begin{aligned}[t]\nx   &=   y \\\\\n   z&=w\n\\end{aligned}";
    let input = format!("\\begin{{equation}}\na+b+{protected}\n\\end{{equation}}\n");
    let formatted = format_with_options(&input, options).unwrap();
    assert!(formatted.contains(protected), "{formatted}");
    assert!(formatted.contains("+ b"), "{formatted}");
    check_format_invariants_with(&input, options.lex_config, |text| {
        format_with_options(text, options)
    })
    .unwrap();
}

#[test]
fn skip_environments_preserves_a_selection_inside_document() {
    let names = ["document".to_owned()];
    let mut options = LatexFormatOptions::default();
    options.skip_environments = &names;
    let input = "\\begin{document}\nKeep   this   paragraph.\n\\end{document}\n";
    let root = parse(input).syntax();
    let position = TextSize::from(input.find("this").unwrap() as u32);
    let replacement =
        format_node_selection_with_options(&root, TextRange::empty(position), options)
            .unwrap()
            .unwrap();
    let start = usize::from(replacement.range.start());
    let end = usize::from(replacement.range.end());
    assert_eq!(replacement.text, input[start..end]);
}

#[test]
fn skip_environments_preserves_docstrip_margins() {
    let names = ["quote".to_owned()];
    let mut options = LatexFormatOptions::default();
    options.skip_environments = &names;
    options.lex_config = dtx_config();
    let protected = "\\begin{quote}\n%      Keep   this   line.\n%  \\end{quote}";
    let input = format!("% Some    prose.\n%\n% {protected}\n");
    let formatted = format_with_options(&input, options).unwrap();
    assert!(formatted.contains(&format!("% {protected}")), "{formatted}");
    assert!(formatted.starts_with("% Some prose.\n"), "{formatted}");
    assert_eq!(format_with_options(&formatted, options).unwrap(), formatted);
}

#[test]
fn baseline_reformats_the_hand_aligned_table() {
    let out = format(HAND_ALIGNED).expect("formats");
    assert_ne!(
        out, HAND_ALIGNED,
        "the fixture must be one the formatter actually rewrites"
    );
}

#[test]
fn format_skip_preserves_the_documented_construct() {
    let src = format!("% badness-format skip: hand-aligned\n{HAND_ALIGNED}");
    let out = format(&src).expect("formats");
    assert_eq!(out, src, "a skipped construct is reproduced byte for byte");
    assert_format_invariants(&src);
}

#[test]
fn format_off_on_preserves_every_block_between_them() {
    let src = format!(
        "% badness-format off\n{HAND_ALIGNED}\n{HAND_ALIGNED}% badness-format on\n{HAND_ALIGNED}"
    );
    let out = format(&src).expect("formats");
    let (suppressed, formatted) = out
        .split_once("% badness-format on\n")
        .expect("the closer survives");
    assert_eq!(
        suppressed,
        &src[..src.find("% badness-format on").expect("has closer")],
        "both blocks inside the region, and the seam between them, stay byte-exact"
    );
    assert_ne!(
        formatted, HAND_ALIGNED,
        "the block after `on` is formatted again"
    );
    assert_format_invariants(&src);
}

#[test]
fn format_skip_file_preserves_the_whole_document() {
    let src = format!("% badness-format skip-file: generated\n{HAND_ALIGNED}");
    assert_eq!(format(&src).expect("formats"), src);
    assert_format_invariants(&src);
}

/// Suppression must not leak past the region: content *outside* it is laid out
/// exactly as if the directives were not there at all.
#[test]
fn suppression_does_not_leak_to_surrounding_content() {
    let prose = "Some     prose    with     collapsible     spacing.\n";
    let src =
        format!("{prose}\n% badness-format off\n{HAND_ALIGNED}% badness-format on\n\n{prose}");
    let out = format(&src).expect("formats");
    assert_eq!(
        out.matches("Some prose with collapsible spacing.").count(),
        2,
        "prose either side of the region still normalizes, got:\n{out}"
    );
}

/// The bare `% badness` family suppresses layout too - it is the combined axis,
/// not a lint-only one.
#[test]
fn combined_family_suppresses_layout() {
    let src = format!("% badness skip: leave it alone\n{HAND_ALIGNED}");
    assert_eq!(format(&src).expect("formats"), src);
    assert_format_invariants(&src);
}

/// An unrecognized directive must format as the ordinary comment it is, never
/// silently suppress - and the lint axis, including its retired spellings, must
/// stay inert here in particular. Those two families still resolve; they simply
/// resolve on the other axis, and nothing about that may reach layout.
#[test]
fn unrecognized_and_lint_directives_do_not_suppress_layout() {
    for lead in [
        "% badness-lint skip deprecated-command: legacy",
        "% badness-lint off",
        "% badness-ignore deprecated-command: legacy",
        "% badness-ignore-file: noisy",
        "% badness-format nonsense",
        "% badness",
        "% an ordinary comment",
    ] {
        let src = format!("{lead}\n{HAND_ALIGNED}");
        let out = format(&src).expect("formats");
        assert_ne!(out, src, "{lead:?} must not suppress the formatter");
    }
}

/// An `off` with no `on` runs to end of file, as it does in every other
/// formatter carrying the directive.
#[test]
fn unclosed_off_runs_to_end_of_file() {
    let src = format!("% badness-format off\n{HAND_ALIGNED}\n{HAND_ALIGNED}");
    assert_eq!(format(&src).expect("formats"), src);
    assert_format_invariants(&src);
}

/// A suppressed region is a preservation-only construct, so it upholds the
/// trivia-perturbation oracle (which [`assert_format_invariants`] runs) by
/// construction: every perturbed variant is reproduced verbatim and is
/// therefore its own fixed point. Asserted on an input with real prose either
/// side, so the perturber has gaps both inside and outside the region to flip.
#[test]
fn suppressed_regions_converge_under_trivia_perturbation() {
    assert_format_invariants(&format!(
        "Prose before, long enough to wrap somewhere along its length.\n\n\
         % badness-format off\n{HAND_ALIGNED}% badness-format on\n\n\
         Prose after, also long enough that the formatter has a decision to make.\n"
    ));
}

// --- declared environments (`badness.toml`) ----------------------------------

/// Format `input` under a project's declarations, through the same engine entry
/// the CLI's stdin path and the language server's fallback take - not a mirror
/// of it, so the oracles below cannot pass on a pipeline nothing ships.
fn format_declared(input: &str, decls: &ResolvedDeclarations) -> Result<String, FormatError> {
    format_with_declarations_sentence(
        input,
        FormatStyle::default(),
        LatexFlavor::Document,
        SentenceOptions::default(),
        decls,
    )
}

/// Resolve a declaration block, written as JSON - the TOML surface belongs to
/// the CLI crate, and the shapes are the same either way.
fn declarations(json: &str) -> ResolvedDeclarations {
    serde_json::from_str::<Declarations>(json)
        .expect("declarations deserialize")
        .resolve()
        .expect("declarations resolve")
}

/// The full invariant suite - whitespace-only, comments, idempotence,
/// losslessness, and the trivia-perturbation oracle - under a declaring config.
///
/// Worth running separately rather than trusting the blind sweep: a declaration
/// changes the tree's *shape*, so it reaches lowerings (grid alignment, math
/// spacing, body indent) that the same bytes never reach without it. An
/// idempotency bug there would be invisible to every other test in this file.
fn assert_declared_format_invariants(input: &str, json: &str) {
    let decls = declarations(json);
    if let Err(msg) = check_format_invariants_with(input, LatexFlavor::Document.into(), |s| {
        format_declared(s, &decls)
    }) {
        panic!("{msg}\nfor declared input: {input:?}");
    }
}

const EQNARRAY_DECL: &str =
    r#"{"environments": {"eqnarray": {"begin": ["\\bea"], "end": ["\\eea"]}}}"#;
const ALIGN_LIKE_DECL: &str = r#"{"environments": {"myenv": {"like": "align"}}}"#;

#[test]
fn latex_format_options_combine_sentence_settings_declarations_and_signatures() {
    let declarations = declarations(EQNARRAY_DECL);
    let package = parse(r"\newenvironment{pkgarg}[1]{Start #1}{End}");
    let signatures = scan_definitions(&package.syntax());
    let mut options = LatexFormatOptions::new(FormatStyle::default().with_wrap(WrapMode::Sentence));
    options.sentence = SentenceOptions::from_lang(Some("de"));
    options.declarations = Some(&declarations);
    options.signatures = Some(&signatures);

    let input = concat!(
        "Dies gilt usw. im Text. Weiter geht es.\n\n",
        "\\bea a&=&b \\\\ &=&c \\eea\n\n",
        "\\begin{pkgarg}\n{x}\nBody text.\n\\end{pkgarg}\n",
    );
    let expected = concat!(
        "Dies gilt usw. im Text.\nWeiter geht es.\n\n",
        "\\bea\n  a & = & b \\\\\n    & = & c\n\\eea\n\n",
        "\\begin{pkgarg}{x}\n  Body text.\n\\end{pkgarg}\n",
    );
    assert_eq!(format_with_options(input, options).unwrap(), expected);
    assert_eq!(format_with_options(expected, options).unwrap(), expected);

    let parsed = parse_with_declarations(input, options.lex_config, &declarations);
    assert!(parsed.errors().is_empty());
    let root = parsed.syntax();
    assert_eq!(format_node_with_options(&root, options).unwrap(), expected);

    let start = TextSize::try_from(input.find("Body text").unwrap()).unwrap();
    let replacement =
        format_node_selection_with_options(&root, TextRange::at(start, TextSize::from(4)), options)
            .unwrap()
            .unwrap();
    assert_eq!(
        &input[replacement.range],
        "\\begin{pkgarg}\n{x}\nBody text.\n\\end{pkgarg}"
    );
    assert_eq!(
        replacement.text,
        "\\begin{pkgarg}{x}\n  Body text.\n\\end{pkgarg}"
    );
}

#[test]
fn declared_inline_lists_preserve_glued_suffixes() {
    let json = r#"{"environments": {"inlineitems": {
        "like": "enumerate*", "begin": ["\\startitems"], "end": ["\\stopitems"]
    }}}"#;
    let decls = declarations(json);
    for (begin, end) in [
        ("\\begin{inlineitems}", "\\end{inlineitems}"),
        ("\\startitems", "\\stopitems"),
    ] {
        let input = format!("{begin}\\item one \\item two{end}. Thus\n");
        let expected = format!("{begin}\n  \\item one\n  \\item two\n{end}. Thus\n");
        assert_eq!(format_declared(&input, &decls).unwrap(), expected);
        assert_declared_format_invariants(&input, json);
    }
}

/// A declared `like` routes the body the way its target's own body is routed:
/// into math, and into the grid layout. `myenv` has no built-in counterpart at
/// all, so nothing but the declaration can produce either.
#[test]
fn a_declared_align_like_environment_lays_out_like_its_target() {
    let decls = declarations(ALIGN_LIKE_DECL);
    let as_env = |name: &str, body: &str| format!("\\begin{{{name}}}\n{body}\\end{{{name}}}\n");

    // Math routing, which is the declaration's own contribution: an operator
    // glued into a `WORD` is split into atoms only inside math.
    let math_body = "a+b = c\n";
    let declared = format_declared(&as_env("myenv", math_body), &decls).expect("formats");
    assert_eq!(declared, "\\begin{myenv}\n  a + b = c\n\\end{myenv}\n");
    let blind = format(&as_env("myenv", math_body)).expect("formats");
    assert!(
        blind.contains("a+b"),
        "undeclared, the body is prose and nothing splits the operator, got:\n{blind}"
    );

    // The grid, on a `&`-carrying body. Alignment alone would not prove the
    // declaration did anything - the generic top-level-`&` arm aligns an
    // unknown environment too - so the claim is the stronger one: the declared
    // environment lays out byte-for-byte as its target does.
    for body in [math_body, "a^2+b &= c \\\\ &= d\n"] {
        let declared = format_declared(&as_env("myenv", body), &decls).expect("formats");
        let spelled = format(&as_env("align", body)).expect("formats");
        assert_eq!(
            declared.replace("myenv", "align"),
            spelled,
            "declared `myenv` must lay out as `align` does, for body {body:?}"
        );
    }
}

#[test]
fn a_declared_alias_lays_out_like_the_environment_it_names() {
    let aliased = format_declared(
        "\\bea a&=&b \\\\ &=&c \\eea\n",
        &declarations(EQNARRAY_DECL),
    )
    .expect("formats");
    assert_eq!(
        aliased, "\\bea\n  a & = & b \\\\\n    & = & c\n\\eea\n",
        "got:\n{aliased}"
    );
}

#[test]
fn declared_alias_layout_upholds_every_invariant() {
    assert_declared_format_invariants("\\bea a&=&b \\\\ &=&c \\eea\n", EQNARRAY_DECL);
    // With prose either side, so the perturber has gaps outside the environment
    // as well as inside it.
    assert_declared_format_invariants(
        "Prose before, long enough that the reflow has a decision to make.\n\n\
         \\bea\n  a &= b \\\\\n  c &= d\n\\eea\n\n\
         Prose after, also long enough to wrap somewhere along its length.\n",
        EQNARRAY_DECL,
    );
}

#[test]
fn declared_environment_layout_upholds_every_invariant() {
    assert_declared_format_invariants(
        "\\begin{myenv}\na&=&b \\\\ &=&c\n\\end{myenv}\n",
        ALIGN_LIKE_DECL,
    );
    // A declared *verbatim* environment: the body is a protected region the
    // formatter may not touch, and the oracle checks it comes back byte-exact.
    assert_declared_format_invariants(
        "\\begin{mycode}\n  keep    this   spacing\n     and this\n\\end{mycode}\n",
        r#"{"environments": {"mycode": {"like": "lstlisting"}}}"#,
    );
}

#[test]
fn grid_row_break_keeps_glued_comment_and_skip() {
    for (env, header, align) in [
        ("align", "", "&"),
        ("gather", "", ""),
        ("tabular", "{cc}", "&"),
    ] {
        let input = format!(
            "\\begin{{{env}}}{header}\n[A,B]{align}=AB-BA\\\\% skip\n[-1ex]\n[B,A]{align}=-[A,B].\n\\end{{{env}}}\n"
        );
        let output = format(&input).unwrap();
        assert!(output.contains("\\\\% skip\n  [-1ex]\n"), "{output}");
        check_format_invariants(&input, FormatStyle::default(), LexConfig::default()).unwrap();
    }
    let spaced = "\\begin{align}\nx&=x\\\\ % comment\ny&=y\n\\end{align}\n";
    assert!(format(spaced).unwrap().contains("\\\\ % comment\n"));
}

#[test]
fn math_preserves_tex_token_arguments() {
    let preamble = "\\def\\point(#1+#2){\\texttt{[#1:#2]}}\n\n";
    for (body, expected) in [
        (r"\number`+=43", r"\number`+ = 43"),
        (r"\char`-+x", r"\char`- + x"),
        (r"\number`+^2", r"\number`+^2"),
        (r"x=\ifx++1\else0\fi", r"x = \ifx++1\else0\fi"),
        (r"\ifx+ +1\else0\fi", r"\ifx+ + 1\else0\fi"),
        (r"\ifx\foo+1\else0\fi", r"\ifx\foo+1\else0\fi"),
        (r"\ifcat +-a+b\fi", r"\ifcat +-a + b\fi"),
        (r"P=\point(1+2)+5", r"P = \point(1+2) + 5"),
        (r"\point(1 +  2)=x", r"\point(1 +  2) = x"),
        (r"\point(a_1+b_2)^2+x", r"\point(a_1+b_2)^2 + x"),
        (r"\sin(1+2)", r"\sin(1 + 2)"),
    ] {
        for math_wrap in [MathWrap::Preserve, MathWrap::SingleLine, MathWrap::Break] {
            let style = FormatStyle::default().with_math_wrap(math_wrap);
            for (input, expected) in [
                (
                    format!("{preamble}${body}$\n"),
                    format!("{preamble}${expected}$\n"),
                ),
                (
                    format!("{preamble}\\[\n{body}\n\\]\n"),
                    format!("{preamble}\\[\n  {expected}\n\\]\n"),
                ),
            ] {
                assert_eq!(
                    format_with_style(&input, style).unwrap(),
                    expected,
                    "{input}"
                );
                check_format_invariants(&input, style, LexConfig::default()).unwrap();
            }
        }
    }
}

#[test]
fn math_relations_stay_tight_to_unsized_openers() {
    let input = r"$I_0\,(=0)$ and $L \; (= N^2)$ and $(<1)$ and $[=0]$";
    let expected = "$I_0\\,(= 0)$ and $L \\; (= N^2)$ and $(< 1)$ and $[= 0]$\n";
    assert_eq!(format(input).unwrap(), expected);

    for (body, expected) in [
        ("( =0) + [<1]", "(= 0) + [< 1]"),
        ("( <=1) = x", "(<= 1) = x"),
        (r"\langle \leq1\rangle", r"\langle\leq 1\rangle"),
        ("( :=_i b)", "(:=_i b)"),
        (r"x_{( \in A)}", r"x_{(\in A)}"),
        (r"\bigl(=0\bigr)", r"\bigl( = 0 \bigr)"),
    ] {
        for math_wrap in [MathWrap::Preserve, MathWrap::SingleLine, MathWrap::Break] {
            let style = FormatStyle::default().with_math_wrap(math_wrap);
            for (input, expected) in [
                (format!("${body}$\n"), format!("${expected}$\n")),
                (
                    format!("\\[\n{body}\n\\]\n"),
                    format!("\\[\n  {expected}\n\\]\n"),
                ),
            ] {
                assert_eq!(
                    format_with_style(&input, style).unwrap(),
                    expected,
                    "{input}, {math_wrap:?}"
                );
                check_format_invariants(&input, style, LexConfig::default()).unwrap();
            }
        }
    }
}

#[test]
fn sized_math_delimiters_have_interior_spacing() {
    for size in ["big", "Big", "bigg", "Bigg"] {
        for (open, close) in [
            ("(", ")"),
            ("[", "]"),
            (r"\langle", r"\rangle"),
            (r"\{", r"\}"),
        ] {
            for (left, right) in [("", ""), ("l", "r")] {
                let gap = if open == r"\langle" { " " } else { "" };
                let body = format!(r"f\{size}{left}{open}{gap}g(x)\{size}{right}{close}");
                let expected = format!(r"f\{size}{left}{open} g(x) \{size}{right}{close}");
                for math_wrap in [
                    MathWrap::Auto,
                    MathWrap::Preserve,
                    MathWrap::SingleLine,
                    MathWrap::Break,
                ] {
                    let style = FormatStyle::default().with_math_wrap(math_wrap);
                    for (input, expected) in [
                        (format!("${body}$\n"), format!("${expected}$\n")),
                        (
                            format!("\\[\n{body}\n\\]\n"),
                            format!("\\[\n  {expected}\n\\]\n"),
                        ),
                    ] {
                        let output = format_with_style(&input, style).unwrap();
                        assert_eq!(output, expected, "{size}, {math_wrap:?}");
                        check_format_invariants(&input, style, LexConfig::default()).unwrap();
                    }
                }
            }
        }
    }
}

#[test]
fn sized_math_delimiters_preserve_structure_and_comments() {
    for (input, expected) in [
        (r"$\bigl|x\bigr|^2$", r"$\bigl| x \bigr|^2$"),
        (
            r"$\Bigl\Vert x\Bigr\Vert_i$",
            r"$\Bigl\Vert x \Bigr\Vert_i$",
        ),
        (r"$\big(\Big[x\Big]\big)$", r"$\big( \Big[ x \Big] \big)$"),
        (r"$\big (  x  \big )$", r"$\big( x \big)$"),
        (r"$x_{\bigl(a+b\bigr)}$", r"$x_{\bigl( a+b \bigr)}$"),
        (r"$\big(\big)$", r"$\big(\big)$"),
        (r"$\big x$", r"$\big x$"),
        (r"$\bigm|$", r"$\bigm|$"),
        (r"$a\bigm|b$", r"$a \bigm| b$"),
        (r"$x_{a\bigm|b}$", r"$x_{a \bigm| b}$"),
        (
            "$\\big% delimiter\n(x\\big)$",
            "$\\big% delimiter\n(x \\big)$",
        ),
        ("$\\big(x% body\n\\big)$", "$\\big( x% body\n\\big)$"),
    ] {
        let expected = format!("{expected}\n");
        assert_eq!(format(input).unwrap(), expected, "{input}");
        check_format_invariants(input, FormatStyle::default(), LexConfig::default()).unwrap();
    }
}

#[test]
fn table_captions_do_not_set_column_widths() {
    for env in ["xltabular", "longtable", "tabularx"] {
        let header = match env {
            "longtable" => "{ll}",
            _ => "{\\linewidth}{lX}",
        };
        for caption in [
            "\\caption{A caption much longer than any table cell}",
            "\\caption*{A caption much longer than any table cell}",
            "\\caption[Short]{A caption much longer than any table cell}",
            "\\captionof{table}{A caption much longer than any table cell}",
        ] {
            for wrap in [WrapMode::Preserve, WrapMode::Sentence, WrapMode::Reflow] {
                let style = FormatStyle::default().with_wrap(wrap);
                let input = format!(
                    "\\begin{{{env}}}{header}\nA & B \\\\\nLong & C \\\\\n{caption} \\\\ % caption\n\\end{{{env}}}\n"
                );
                let output = format_with_style(&input, style).unwrap();
                assert!(output.contains("  A    & B"), "{output}");
                assert!(
                    output.contains(&format!("  {caption} \\\\ % caption")),
                    "{output}"
                );
                check_format_invariants(&input, style, LexConfig::default()).unwrap();
            }
        }
    }
}

#[test]
fn preserves_ambiguous_dollar_math_in_document_and_range() {
    let paragraph = "We define $$. Then\n$$\na = b\n$$";
    let input = format!(
        "\\documentclass{{article}}\n\\begin{{document}}\n\n{paragraph}\n\nOther   prose.\n\n\\end{{document}}\n"
    );
    let expected = input.replace("Other   prose.", "Other prose.");
    let style = FormatStyle::default();
    let formatted = format_with_style(&input, style).unwrap();
    assert_eq!(formatted, expected);
    assert_eq!(format_with_style(&formatted, style).unwrap(), formatted);

    let root = badness_parser::parser::parse(paragraph).syntax();
    let start = 0u32;
    let range = rowan::TextRange::new(start.into(), (start + paragraph.len() as u32).into());
    assert_eq!(
        format_node_range_with_signatures(&root, style, &SignatureDb::default(), range).unwrap(),
        paragraph
    );
}

#[test]
fn preserves_margins_on_ambiguous_dollar_math_in_dtx() {
    let paragraph = "% We define $$. Then\n% $$\n% a=b\n% $$\n";
    for input in [
        paragraph.to_owned(),
        format!("% First paragraph.\n%\n{paragraph}"),
        format!("% \\begin{{quote}}\n{paragraph}% \\end{{quote}}\n"),
    ] {
        let style = FormatStyle::default();
        let formatted = format_with_style_flavored(&input, style, dtx_config()).unwrap();
        assert!(formatted.contains(paragraph), "{formatted}");
        assert_eq!(
            format_with_style_flavored(&formatted, style, dtx_config()).unwrap(),
            formatted
        );
    }
}

#[test]
fn preserves_ambiguous_dollar_math_in_an_indented_environment() {
    let input = "\\begin{quote}\n$$x$$ a $$\n\\end{quote}\n";
    let expected = "\\begin{quote}\n  $$x$$ a $$\n\\end{quote}\n";
    let style = FormatStyle::default();
    assert_eq!(format_with_style(input, style).unwrap(), expected);
    assert_eq!(format_with_style(expected, style).unwrap(), expected);
}

#[test]
fn xymatrix_aligns_rows_and_preserves_arrow_syntax() {
    let input = r"\[
\xymatrix@1@C=3pc{%
A\ar@{->}[r]&B \\ % row one
 & {C\&D}\ar[l] \\
 E & F}
\]
";
    let expected = r"\[
  \xymatrix@1@C=3pc{%
    A\ar@{->}[r] & B            \\ % row one
                 & {C\&D}\ar[l] \\
    E            & F
  }
\]
";
    assert_eq!(
        format_with_style(input, FormatStyle::default()).unwrap(),
        expected
    );
    assert_format_invariants(input);

    let plain = r"$$\xymatrix{A&B\\C&D}$$";
    let expected_plain = "$$\n  \\xymatrix{\n    A & B \\\\\n    C & D\n  }\n$$\n";
    assert_eq!(
        format_with_style(plain, FormatStyle::default()).unwrap(),
        expected_plain
    );
    assert_format_invariants(plain);

    let inline = r"$\xymatrix @C=3pc {A&B\\C&D}$";
    let expected_inline = "$\\xymatrix @C=3pc {\n  A & B \\\\\n  C & D\n}$\n";
    assert_eq!(
        format_with_style(inline, FormatStyle::default()).unwrap(),
        expected_inline
    );
    assert_format_invariants(inline);
}

#[test]
fn xymatrix_preserves_cell_content() {
    let input = "$\\xymatrix{\\textbf{Hello }\\textbf{world}&B\\\\C\u{a0}&D}$";
    let output = format_with_style(input, FormatStyle::default()).unwrap();
    assert!(output.contains(r"\textbf{Hello }\textbf{world} & B"));
    assert!(output.contains("C\u{a0} "));
    assert_format_invariants(input);

    let multiline = r"$\xymatrix{\textbf{Hello
 world}&B}$";
    assert_eq!(
        format_with_style(multiline, FormatStyle::default()).unwrap(),
        format!("{multiline}\n")
    );
    assert_format_invariants(multiline);
}

#[test]
fn xymatrix_setup_gaps_converge() {
    let expected = "\\xymatrix @C=3pc {\n  A & B\n}\n";
    for (before, after) in [(" ", " "), ("\n", " "), (" ", "\n"), ("\n", "\n")] {
        let input = format!("\\xymatrix{before}@C=3pc{after}{{A&B}}");
        assert_eq!(
            format_with_style(&input, FormatStyle::default()).unwrap(),
            expected
        );
        assert_format_invariants(&input);
    }
    assert_format_invariants("\\xymatrix@C=3pc\n{A&B}");
    assert_format_invariants("\\xymatrix@C=3pc\n\n{A&B}");
}

#[test]
fn xymatrix_layout_is_stable_inside_nested_opaque_groups() {
    let input = format!("{}{}{}", "{".repeat(20), r"\xymatrix{A&B}", "}".repeat(20));
    let output = format_with_style(&input, FormatStyle::default()).unwrap();
    assert!(output.contains("A & B"));
    assert_format_invariants(&input);
}

#[test]
fn empty_inline_option_preserves_adjacent_dollars() {
    for input in ["\\checkdollars[$$]\n", "\\checkdollars[$ $]\n"] {
        assert_eq!(
            format_with_style(input, FormatStyle::default()).unwrap(),
            input
        );
    }
}
