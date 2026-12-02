//! Share field deletion between empty and duplicate field fixes so both
//! use the same delimiter and suppression checks.

use rowan::{TextRange, TextSize};

use crate::bib::ast::{cite_key, fields};
use crate::bib::linter::suppression::BibSuppressionMap;
use crate::bib::syntax::{SyntaxKind, SyntaxNode};
use crate::linter::Fix;

/// Delete a field and its separator using CST ranges. Return no fix when
/// the field has no regular entry or the deletion would remove a
/// suppression directive or its target. The formatter handles alignment.
pub fn field_deletion_fix(
    field: &SyntaxNode,
    description: String,
    suppressions: &BibSuppressionMap,
) -> Option<Fix> {
    let entry = field.parent()?;
    if entry.kind() != SyntaxKind::ENTRY {
        return None;
    }
    let siblings: Vec<SyntaxNode> = fields(&entry).collect();
    let index = siblings.iter().position(|f| f == field)?;

    let (start, end) = if siblings.len() == 1 {
        // Remove the comma after the key when no fields will remain.
        let (_, key_range) = cite_key(&entry)?;
        let close = entry
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| matches!(t.kind(), SyntaxKind::R_BRACE | SyntaxKind::R_PAREN))
            .last()?;
        (key_range.end(), close.text_range().start())
    } else if index + 1 == siblings.len() {
        // Remove the previous field's trailing comma. Stop at this field's last
        // non-trivia token because its value may absorb the newline before the
        // closing delimiter.
        let prev = &siblings[index - 1];
        (prev.text_range().end(), content_end(field))
    } else {
        let next = &siblings[index + 1];
        (field.text_range().start(), next.text_range().start())
    };
    if suppressions.blocks_field_deletion(field.text_range(), TextRange::new(start, end)) {
        return None;
    }
    Some(Fix::safe(
        usize::from(start),
        usize::from(end),
        "",
        description,
    ))
}

/// The byte offset just past the field's last non-trivia token, excluding any
/// trailing whitespace/newline the value absorbed.
fn content_end(field: &SyntaxNode) -> TextSize {
    field
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !matches!(t.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE))
        .map(|t| t.text_range().end())
        .max()
        .unwrap_or_else(|| field.text_range().end())
}
