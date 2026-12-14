//! Interfaces shared by the Badness engine crates, editor, and benchmarks.
//!
//! Enable the `unstable` Cargo feature to use these items. They may change in
//! any release.

pub mod conditional {
    //! Primitives for scanning TeX conditionals.
    pub use crate::parser::conditional::{FlowWord, OpenerScan, Word};
}
pub use crate::parser::core::parse_with_declarations_resolved;
pub use crate::parser::edit::{Edit, apply_edits, diff_edit, try_apply_edits};
pub use crate::parser::grammar::is_def_prefix_command;
pub use crate::parser::lexer::{ExplToggle, ParseCtx, expl_toggle, is_word_char, lex_with};
pub use crate::parser::reparse::{
    ReparseBase, ReparseTier, Reparsed, fingerprint, reparse, reparse_edits,
};
pub use crate::semantic::signature::cwl::{CwlDb, cwl};

pub mod ast {
    //! Kind-agnostic LaTeX readers.
    pub use crate::ast::helpers::*;
}

pub mod bib_ast {
    //! Kind-agnostic BibTeX readers.
    pub use crate::bib::ast::helpers::*;
}
