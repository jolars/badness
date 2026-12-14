//! The BibTeX and BibLaTeX formatter. [`core`] lowers the CST to the
//! layout IR shared with the LaTeX formatter.

use badness_parser::bib::comment_directive;

use crate::bib::syntax::SyntaxNode;
use crate::directives::Verb;

pub mod core;
mod sort;

pub use core::{FormatError, format, format_node, format_with_style};

/// Lint directives keep their attachment during formatting.
fn lint_directive_verb(node: &SyntaxNode) -> Option<Verb> {
    comment_directive(node)
        .and_then(|directive| directive.axis.covers_lint().then_some(directive.verb))
}
