//! Signature scopes for formatting documents that load local definitions.

pub use badness_parser::semantic::{SignatureDb, scan_definitions};

pub(crate) use badness_parser::semantic::{
    ArgKind, ArgSpec, ArgumentDomain, CitationPlacement, ContentKind, DelimiterRole, MathClass,
    Signatures, expl3, match_arg_slot, match_verbatim_arg_slot, math_atoms, signature, tikz,
};
