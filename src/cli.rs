//! The `badness` command-line surface.
//!
//! This module depends only on the standard library and Clap so the
//! build script can generate completions, man pages, and the CLI reference.
//! The binary converts the options to library types.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

use crate::width::{MAX_WIDTH, MIN_INDENT_WIDTH, MIN_LINE_WIDTH};

/// CLI surface for `formatter::WrapMode`. Kept here (not in the formatter) so the
/// formatter API stays clap-free.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WrapArg {
    /// Greedy fill: wrap words to the line width (default).
    Reflow,
    /// Preserve acceptable authored breaks and rebalance only nearby text
    /// (revision-stable wrapping).
    Stable,
    /// Put each sentence on one line, regardless of width.
    Sentence,
    /// Start each sentence on a new line and wrap long sentences to the line width.
    SentenceWrap,
    /// Keep authored breaks and add sentence breaks, regardless of width.
    Semantic,
    /// Keep authored and sentence breaks, and wrap overlong lines to the line width.
    SemanticWrap,
    /// Leave authored line breaks untouched.
    Preserve,
}

/// CLI surface for `formatter::ItemIndent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ItemIndentArg {
    /// Align continuations under the body following a bare `\item ` (default).
    Hang,
    /// Indent continuations by one indent-width step.
    Indent,
    /// Align continuations with the `\item` command.
    None,
}

/// When to colorize output. Mirrors arity's global `--color` so the two CLIs
/// agree on the spelling and on `NO_COLOR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum ColorChoice {
    /// Colorize when writing to a terminal and `NO_COLOR` is unset (default).
    #[default]
    Auto,
    /// Always colorize.
    Always,
    /// Never colorize.
    Never,
}

/// CLI surface for the lint renderer's `OutputMode`. Kept here for the same
/// reason as [`WrapArg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LintOutput {
    /// Source-snippet output with caret spans, on stderr (default).
    Pretty,
    /// One `path:line:col: severity [rule] message` line per finding, on
    /// stderr.
    Concise,
    /// A machine-readable JSON array of findings on stdout, with byte-offset
    /// ranges and fix data. Clean runs emit `[]`, including when all inputs
    /// are skipped under `--force-exclude`. Serialization errors go to stderr.
    Json,
}

/// CLI surface for `formatter::MathWrap` (display-math line breaking). Kept
/// here for the same reason as [`WrapArg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum MathWrapArg {
    /// Preserve math breaks in preserve mode and wrap them in other modes
    /// (default).
    Auto,
    /// Keep authored line breaks inside display-math bodies.
    Preserve,
    /// Never insert breaks; a long body overflows the line width.
    SingleLine,
    /// Break a too-long body before its top-level operators (amsmath style).
    Break,
}

/// CLI surface for `formatter::LineEnding`. Kept here for the same reason as
/// [`WrapArg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LineEndingArg {
    /// Keep the endings the file was written with (default).
    Auto,
    /// Always LF (`\n`).
    Lf,
    /// Always CRLF (`\r\n`).
    Crlf,
    /// The platform's convention: CRLF on Windows, LF elsewhere.
    Native,
}

#[derive(Parser)]
#[command(
    name = "badness",
    version,
    about = "A formatter, linter, and language server for LaTeX"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
    /// Use this configuration for all inputs to `format`, `lint`, `parse`, or
    /// `debug format`. By default, discovery uses the input file's directory
    /// or the working directory for stdin without a filename.
    #[arg(long, value_name = "PATH", global = true, conflicts_with = "no_config")]
    pub config: Option<PathBuf>,
    /// Ignore any `badness.toml` (project, `$BADNESS_CONFIG`, or global) and
    /// use built-in defaults.
    #[arg(long, global = true)]
    pub no_config: bool,
    /// When to use color in output.
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto, global = true, value_name = "WHEN")]
    pub color: ColorChoice,
    /// Suppress non-essential output (errors are still shown). Under
    /// `format --check` this drops the per-file diff, leaving the list of files
    /// that would be reformatted and the summary.
    #[arg(long, short = 'q', global = true)]
    pub quiet: bool,
}

#[derive(Subcommand)]
pub enum Command {
    /// Format LaTeX source.
    ///
    /// With paths, formats each file in place. Reads stdin (to stdout) when
    /// given `-`, or when paths are omitted and stdin is not a terminal.
    ///
    /// To preserve specific environments, set `skip-environments` in the
    /// `[format]` section of `badness.toml`.
    ///
    /// Supported extensions are `.tex`, `.sty`, `.cls`, `.dtx`, `.ins`, `.tikz`,
    /// `.pgf`, and `.bib`. Binary PGF images are skipped during directory scans.
    Format {
        /// Files or directories to format. Pass `-` for stdin, which is also
        /// read when paths are omitted and stdin is not a terminal.
        paths: Vec<PathBuf>,
        /// Report which files would change without writing them. Exits with 1
        /// if any file would change, or 2 if the check cannot complete. Requires path arguments: there
        /// is no file on disk to report on when reading stdin.
        #[arg(long)]
        check: bool,
        /// Treat stdin as BibTeX if this path ends in `.bib`, or LaTeX otherwise.
        /// Use the path's directory for config discovery. Badness reads the
        /// content from stdin.
        #[arg(long, value_name = "PATH")]
        stdin_filepath: Option<PathBuf>,
        /// Target line width from 0 to 1000. Set 0 to disable width-based wrapping.
        #[arg(long, value_parser = clap::value_parser!(u32).range(i64::from(MIN_LINE_WIDTH)..=i64::from(MAX_WIDTH)))]
        line_width: Option<u32>,
        /// Spaces per indent step, from 1 to 1000.
        #[arg(long, value_parser = clap::value_parser!(u32).range(i64::from(MIN_INDENT_WIDTH)..=i64::from(MAX_WIDTH)))]
        indent_width: Option<u32>,
        /// How to indent continuation lines in list items.
        #[arg(long, value_enum)]
        item_indent: Option<ItemIndentArg>,
        /// Wrapping preset for prose, code, and display math.
        #[arg(long, value_enum)]
        wrap: Option<WrapArg>,
        /// How to lay out line breaks inside display math.
        #[arg(long, value_enum)]
        math_wrap: Option<MathWrapArg>,
        /// How to spell the line breaks in the formatted output.
        #[arg(long, value_enum)]
        line_ending: Option<LineEndingArg>,
        /// Gitignore-style pattern to skip during directory discovery (repeatable).
        /// Added on top of any `exclude`/`extend-exclude` from `badness.toml`.
        #[arg(long, value_name = "PATTERN")]
        exclude: Vec<String>,
        /// Apply exclude patterns to files named explicitly on the command line
        /// too (they are normally always processed). For runners like pre-commit
        /// that pass staged files as arguments.
        #[arg(long)]
        force_exclude: bool,
    },
    /// Lint LaTeX source, reporting parse diagnostics.
    ///
    /// With paths, lints each file. Reads stdin when given `-`, or when paths
    /// are omitted and stdin is not a terminal. Exits with 1 for findings or 2
    /// if linting cannot complete.
    ///
    /// Supported extensions are `.tex`, `.sty`, `.cls`, `.dtx`, `.ins`, `.tikz`,
    /// `.pgf`, and `.bib`. Binary PGF images are skipped during directory scans.
    Lint {
        /// Files or directories to lint. Pass `-` for stdin, which is also
        /// read when paths are omitted and stdin is not a terminal.
        paths: Vec<PathBuf>,
        /// Apply safe autofixes in place, then report what remains. Requires
        /// path arguments; has no effect on stdin (there is nothing to write).
        #[arg(long)]
        fix: bool,
        /// Also apply fixes that may change typeset output (requires `--fix`).
        #[arg(long)]
        unsafe_fixes: bool,
        /// Treat stdin as BibTeX if this path ends in `.bib`, or LaTeX otherwise.
        /// Use the path's directory for config discovery. Badness reads the
        /// content from stdin.
        #[arg(long, value_name = "PATH")]
        stdin_filepath: Option<PathBuf>,
        /// Gitignore-style pattern to skip during directory discovery (repeatable).
        /// Added on top of any `exclude`/`extend-exclude` from `badness.toml`.
        #[arg(long, value_name = "PATTERN")]
        exclude: Vec<String>,
        /// Apply exclude patterns to files named explicitly on the command line
        /// too (they are normally always processed). For runners like pre-commit
        /// that pass staged files as arguments.
        #[arg(long)]
        force_exclude: bool,
        /// Set the base rule selection (repeatable). Overrides `[lint] select` from
        /// `badness.toml` when given.
        #[arg(long, value_name = "RULE")]
        select: Vec<String>,
        /// Enable additional rules alongside `--select` or the defaults
        /// (repeatable). Added to `[lint] extend-select` from `badness.toml`.
        #[arg(long, value_name = "RULE")]
        extend_select: Vec<String>,
        /// Disable these rules (repeatable). Overrides `[lint] ignore` from
        /// `badness.toml` when given.
        #[arg(long, value_name = "RULE")]
        ignore: Vec<String>,
        /// Print the description and examples for a rule id, then exit. Ignores
        /// paths, config, and fixes.
        #[arg(long, value_name = "RULE")]
        explain: Option<String>,
        /// Output format for findings. The human modes write to stderr; `json`
        /// writes to stdout.
        #[arg(long, value_enum, default_value_t = LintOutput::Pretty)]
        output: LintOutput,
    },
    /// Parse LaTeX source and print its concrete syntax tree (CST).
    ///
    /// A debugging aid: prints the lossless parse tree as an indented
    /// `KIND@range` listing, with token text, followed by any parse errors.
    /// With a path, parses that file. Reads stdin when given `-`, or when the
    /// path is omitted and stdin is not a terminal.
    Parse {
        /// File to parse. Pass `-` for stdin, which is also read when the
        /// path is omitted and stdin is not a terminal.
        path: Option<PathBuf>,
    },
    /// Run the language server over stdio.
    Lsp,
    /// Answer a PDF viewer's inverse (backward) search.
    ///
    /// In Zathura, set the inverse-search command with
    /// `--synctex-editor-command "badness inverse-search --input %{input} --line
    /// %{line}"`. The position is handed to a running badness language server,
    /// which reveals it in your editor via `window/showDocument`, so the file must
    /// belong to a workspace some editor currently has open.
    InverseSearch {
        /// The `.tex` file the viewer resolved.
        #[arg(long, short, value_name = "PATH")]
        input: PathBuf,
        /// One-based line number, as emitted by SyncTeX-aware viewers.
        ///
        /// Supply either this option or `--line0`.
        #[arg(
            long,
            short,
            alias = "line1",
            value_name = "LINE",
            conflicts_with = "line0"
        )]
        line: Option<u32>,
        /// Line number counting from 0, for a viewer that reports it that way.
        #[arg(long, value_name = "LINE")]
        line0: Option<u32>,
        /// Column, counting from 0, when the viewer supplies one.
        #[arg(long, value_name = "COLUMN", default_value_t = 0)]
        character: u32,
        /// Directory holding the servers' IPC advertisements. Defaults to
        /// `$BADNESS_IPC_DIR`, then a per-user directory under the runtime (or
        /// temporary) directory.
        #[arg(long, value_name = "DIR")]
        ipc_dir: Option<PathBuf>,
    },
    /// Write a commented starter `badness.toml` to the current directory.
    Init {
        /// Overwrite an existing `badness.toml`.
        #[arg(long)]
        force: bool,
    },
    /// Debug utilities for parser and formatter diagnostics, and test
    /// scaffolding.
    ///
    /// Intended for CI smoke tests and local triage; hidden from help and the
    /// generated docs, and covered by no stability promise.
    #[command(hide = true)]
    Debug {
        #[command(subcommand)]
        command: DebugCommand,
    },
}

/// Subcommands under `badness debug`.
#[derive(Subcommand)]
pub enum DebugCommand {
    /// Check formatter and parser invariants per file, writing nothing back.
    ///
    /// Runs the selected checks (losslessness: `reconstruct(x) == x`;
    /// idempotency: `fmt(fmt(x)) == fmt(x)`; trivia: every perturbed
    /// `fmt(perturb(x))` is a fixed point, opt-in) over each input file.
    /// `--report` emits a Markdown summary to stdout; `--dump-dir` writes
    /// per-pass artifacts for triage.
    Format {
        /// Files or directories to check.
        paths: Vec<PathBuf>,
        /// Which invariant checks to run.
        #[arg(long, value_enum, default_value = "all")]
        checks: DebugChecksArg,
        /// Maximum line width before the formatter breaks a line (overrides
        /// config; the multi-width corpus sweep's knob). Use 0 to disable
        /// width-based wrapping.
        #[arg(long, value_parser = clap::value_parser!(u32).range(i64::from(MIN_LINE_WIDTH)..=i64::from(MAX_WIDTH)))]
        line_width: Option<u32>,
        /// Wrapping preset for prose, code, and display math (the trivia checks
        /// ignore this and pin `reflow`).
        #[arg(long, value_enum)]
        wrap: Option<WrapArg>,
        /// Emit a Markdown report to stdout instead of log lines.
        #[arg(long)]
        report: bool,
        /// Directory where per-pass artifacts are written on failure.
        #[arg(long, value_name = "DIR")]
        dump_dir: Option<PathBuf>,
        /// Write pass artifacts even when all checks pass.
        #[arg(long, requires = "dump_dir")]
        dump_passes: bool,
        /// Gitignore-style pattern to skip during directory discovery (repeatable).
        /// Added on top of any `exclude`/`extend-exclude` from `badness.toml`.
        #[arg(long, value_name = "PATTERN")]
        exclude: Vec<String>,
        /// Apply exclude patterns to files named explicitly on the command line
        /// too (they are normally always processed).
        #[arg(long)]
        force_exclude: bool,
    },
    /// Write the trailing arguments to a file, one per line, and exit 0.
    ///
    /// A stand-in PDF viewer for the forward-search integration tests: it is the
    /// one program guaranteed to exist on every platform CI runs on, and it
    /// records exactly what `%f`/`%p`/`%l` expanded to.
    EchoArgs {
        /// File to write the arguments to.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        /// The arguments to record. Taken verbatim, so a leading `-` or a `%`
        /// placeholder is never interpreted.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

/// Which checks `badness debug format` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DebugChecksArg {
    /// Only the formatter fixed-point check: `fmt(fmt(x)) == fmt(x)`.
    Idempotency,
    /// Only the parser round-trip check: `reconstruct(x) == x`.
    Losslessness,
    /// Check whether equivalent newline and space variants format to a
    /// fixed point. Uses reflow regardless of `--wrap` and skips BibTeX.
    Trivia,
    /// Check whether equivalent newline and space variants produce identical
    /// output. This can flag preserved author breaks. Uses reflow regardless
    /// of `--wrap` and skips BibTeX.
    TriviaStrict,
    /// Losslessness and idempotency (default). Does not include either trivia
    /// check.
    All,
}
