//! Compatibility re-export of the parser, which lives in the
//! `badness-parser` crate.

pub use badness_parser::parser::*;
pub use badness_parser::unstable::{
    Edit, ParseCtx, ReparseBase, is_def_prefix_command, parse_with_declarations_resolved,
    reparse_edits, try_apply_edits,
};
