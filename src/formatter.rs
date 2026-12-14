//! CLI/LSP bridge over the [`badness_formatter`] engine.
//!
//! The formatting engine lives in the `badness-formatter` crate; this module
//! re-exports it and hosts the CLI-side concerns that do not belong in the
//! published engine: the batch path-walking check API ([`check`]) and the
//! disk-backed package-aware entries ([`format_file_with_packages`]), which
//! pull local `.sty`/`.cls` signatures in via [`crate::semantic::load`].

pub mod check;

pub use badness_formatter::formatter::*;

pub use check::{
    ChangedFile, CheckError, CheckResult, check_paths, check_paths_with_options,
    check_paths_with_style,
};

use crate::declarations::ResolvedDeclarations;
use crate::parser::{LexConfig, parse_with_declarations};
use crate::semantic::disk_scope_signatures;

/// Format an on-disk file's `content` (located at `path`, parsed under `config`),
/// pulling the signatures of its local loaded packages in from disk so calls to
/// package-defined macros are shaped correctly. The shared CLI entry for both
/// `format` and `format --check` - using one entry keeps the two consistent, so a
/// formatted file checks clean. `path`'s directory anchors local `.sty`/`.cls`
/// resolution; stdin (no path) uses [`format_with_style_flavored`] instead.
pub fn format_file_with_packages(
    content: &str,
    path: &std::path::Path,
    style: FormatStyle,
    config: impl Into<LexConfig>,
    declared: &ResolvedDeclarations,
) -> Result<String, FormatError> {
    format_file_with_packages_sentence(
        content,
        path,
        style,
        config,
        SentenceOptions::default(),
        declared,
    )
}

/// Like [`format_file_with_packages`] but with explicit [`SentenceOptions`]
/// for the sentence-based wrap modes.
pub fn format_file_with_packages_sentence(
    content: &str,
    path: &std::path::Path,
    style: impl Into<FormatOptions>,
    config: impl Into<LexConfig>,
    sentence: SentenceOptions<'_>,
    declared: &ResolvedDeclarations,
) -> Result<String, FormatError> {
    let mut options = LatexFormatOptions::new(style);
    options.lex_config = config.into();
    options.sentence = sentence;
    options.declarations = Some(declared);
    format_file_with_packages_options(content, path, options)
}

/// Format an on-disk file with resolved LaTeX options and its disk-backed signature scope.
pub(crate) fn format_file_with_packages_options(
    content: &str,
    path: &std::path::Path,
    options: LatexFormatOptions<'_>,
) -> Result<String, FormatError> {
    let default_declarations = ResolvedDeclarations::default();
    let declared = options.declarations.unwrap_or(&default_declarations);
    let parsed = parse_with_declarations(content, options.lex_config, declared);
    if !parsed.errors().is_empty() {
        return Err(FormatError::ParseErrors {
            count: parsed.errors().len(),
        });
    }
    let root = parsed.syntax();
    let external = disk_scope_signatures(&root, path, declared);
    let mut options = options;
    options.signatures = Some(&external);
    options.declarations = None; // Already in the disk-backed signature scope.
    format_node_with_options(&root, options)
}
