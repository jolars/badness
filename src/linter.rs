//! Lint the lossless CST and semantic model. The CLI and language server share
//! the traversal, suppression lookup, and fix application.

pub mod check;
pub(crate) mod conditional;
pub mod diagnostic;
pub mod docs;
pub(crate) mod expl3;
pub mod fix;
pub mod render;
pub mod rules;
pub mod suppression;

pub use check::{check_document, check_document_fixable, lint_document};
pub use diagnostic::{Applicability, Diagnostic, Edit, Fix, RelatedInfo, Severity};
pub use fix::{FixOutcome, MultiFixOutcome, apply_fixes, apply_fixes_multi};
pub use render::{OutputMode, render_findings};
pub use rules::RuleSelection;
