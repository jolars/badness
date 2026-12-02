//! BibTeX rule dispatch and the registry of built-in rules. Rules run on
//! individual files and share their field database through [`BibRuleContext`].

use std::path::Path;

use crate::bib::semantic::{BibFieldDb, Model};
use crate::bib::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};
use crate::linter::diagnostic::{Diagnostic, Severity};
pub use crate::linter::rules::Example;

pub mod deprecated_suppression_syntax;
pub mod duplicate_field;
pub mod duplicate_key;
pub mod edits;
pub mod empty_field;
pub mod encoding_hints;
pub mod inert_suppression;
pub mod missing_required_field;
pub mod title_capitalization;
pub mod undefined_string;
pub mod unexplained_suppression;
pub mod unknown_field;
pub mod unused_string;

pub use deprecated_suppression_syntax::DeprecatedSuppressionSyntax;
pub use duplicate_field::DuplicateField;
pub use duplicate_key::DuplicateKey;
pub use empty_field::EmptyField;
pub use encoding_hints::EncodingHints;
pub use inert_suppression::InertSuppression;
pub use missing_required_field::MissingRequiredField;
pub use title_capitalization::TitleCapitalization;
pub use undefined_string::UndefinedString;
pub use unexplained_suppression::UnexplainedSuppression;
pub use unknown_field::UnknownField;
pub use unused_string::UnusedString;

/// Context for linting one bibliography. The driver sets the diagnostic
/// path after dispatch, so rules can leave that field empty.
pub struct BibRuleContext<'a> {
    pub path: &'a Path,
    pub root: &'a SyntaxNode,
    pub model: &'a Model,
    /// The built-in field/entry signature database ([`crate::bib::semantic::builtin`]).
    pub db: &'a BibFieldDb,
    pub(crate) suppressions: &'a super::suppression::BibSuppressionMap,
}

/// A BibTeX lint rule. Rules share one [`traversal`](super::check::lint_document)
/// to avoid repeated walks of the same tree. Use [`Self::interests`] and
/// [`Self::check`] for local syntax, or use [`Self::check_file`] for
/// file-wide facts such as string macro definitions.
pub trait BibRule: Send + Sync {
    /// The stable, kebab-case identifier reported as the diagnostic's `rule`.
    fn id(&self) -> &'static str;

    /// The severity a rule emits unless it overrides per-finding.
    fn default_severity(&self) -> Severity {
        Severity::Warning
    }

    /// Whether the rule runs when neither `select` nor `ignore` names it.
    fn default_enabled(&self) -> bool {
        true
    }

    /// Markdown explanation of what the rule flags and why. Every shipped
    /// rule needs a description for the generated reference.
    fn description(&self) -> &'static str {
        ""
    }

    /// Runnable examples for the generated reference. Every shipped rule
    /// needs at least one example, and each example must trigger that rule.
    fn examples(&self) -> &'static [Example] {
        &[]
    }

    /// Syntax kinds passed to [`Self::check`]. Whole-file rules leave this empty.
    fn interests(&self) -> &'static [SyntaxKind] {
        &[]
    }

    /// Check an element whose kind is in [`Self::interests`].
    fn check(&self, el: &SyntaxElement, ctx: &BibRuleContext<'_>, sink: &mut Vec<Diagnostic>) {
        let _ = (el, ctx, sink);
    }

    /// Check file-wide facts once the shared traversal is finished.
    fn check_file(&self, ctx: &BibRuleContext<'_>, sink: &mut Vec<Diagnostic>) {
        let _ = (ctx, sink);
    }
}

/// Every built-in bib rule, in registry order.
pub fn all_rules() -> Vec<Box<dyn BibRule>> {
    vec![
        Box::new(DuplicateKey),
        Box::new(DeprecatedSuppressionSyntax),
        Box::new(InertSuppression),
        Box::new(UnexplainedSuppression),
        Box::new(MissingRequiredField),
        Box::new(UnknownField),
        Box::new(EmptyField),
        Box::new(DuplicateField),
        Box::new(UnusedString),
        Box::new(UndefinedString),
        Box::new(TitleCapitalization),
        Box::new(EncodingHints),
    ]
}

/// Keep these IDs in the same order as [`all_rules`].
pub const ALL_BIB_RULE_IDS: &[&str] = &[
    "duplicate-key",
    "deprecated-suppression-syntax",
    "inert-suppression",
    "unexplained-suppression",
    "missing-required-field",
    "unknown-field",
    "empty-field",
    "duplicate-field",
    "unused-string",
    "undefined-string",
    "title-capitalization",
    "encoding-hints",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_and_id_list_agree() {
        let ids: Vec<&str> = all_rules().iter().map(|r| r.id()).collect();
        assert_eq!(ids, ALL_BIB_RULE_IDS);
    }
}
