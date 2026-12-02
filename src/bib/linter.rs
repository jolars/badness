//! Run BibTeX rules over the CST and semantic model. Share diagnostic types
//! and byte-range fixes with the LaTeX linter so both languages use the same
//! reporting and fix application.
//!
//! [`suppression`] handles BibTeX directive placement in `@comment` entries
//! and `%` line comments.

pub mod check;
pub mod docs;
pub mod rules;
pub mod suppression;

pub use check::{check_document, lint_document};
pub use rules::{ALL_BIB_RULE_IDS, BibRule, BibRuleContext, all_rules};
pub use suppression::BibSuppressionMap;

pub use crate::linter::{Applicability, Diagnostic, Fix, FixOutcome, Severity, apply_fixes};
