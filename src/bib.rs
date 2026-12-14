//! BibTeX completion, document links, outline, and linting. Re-exports the
//! parser and formatter so callers can access the pipeline from one module.

pub use badness_formatter::bib::*;
pub use badness_parser::bib::{comment_directive, format_suppression_spans};

pub mod ast {
    pub use badness_parser::unstable::bib_ast::*;
}

pub mod completion;
pub mod document_link;
pub mod linter;
pub mod outline;
