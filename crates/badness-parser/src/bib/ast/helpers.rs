//! Kind-agnostic readers shared by the engine crates.

use rowan::TextRange;

use super::{AstNode, EntryType, Field, FieldName, Key, Value, child, children, nodes};
#[cfg(feature = "unstable")]
use crate::bib::syntax::SyntaxKind;
use crate::bib::syntax::SyntaxNode;

/// The entry type of an `ENTRY` / `STRING_ENTRY` / ... node -- the word following `@`
/// (e.g. `"article"`, `"string"`). `None` for a malformed entry with no `ENTRY_TYPE`
/// child. Case is preserved; callers normalize.
pub fn entry_type(entry: &SyntaxNode) -> Option<String> {
    child::<EntryType>(entry).and_then(|t| t.text())
}

/// The cite key of a regular `ENTRY` and the byte range of its `KEY` node. `None` when
/// the entry has no key (a recovery case) or the key is empty.
pub fn cite_key(entry: &SyntaxNode) -> Option<(String, TextRange)> {
    let key = child::<Key>(entry)?;
    key.text().map(|text| (text, key.syntax().text_range()))
}

/// The macro name defined by a `STRING_ENTRY` (`@string{ name = value }`) and the
/// byte range of its `FIELD_NAME` node. `None` for a malformed `@string` with no
/// `name = ...` field.
pub fn string_def_name(string_entry: &SyntaxNode) -> Option<(String, TextRange)> {
    let name = child::<Field>(string_entry)?.name_node()?;
    name.text().map(|text| (text, name.syntax().text_range()))
}

/// The `FIELD` children of an entry, in source order.
pub fn fields(entry: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    children::<Field>(entry).map(|f| f.syntax().clone())
}

/// The source field associated with a `%` comment in a regular entry.
#[cfg(feature = "unstable")]
pub enum FieldCommentPlacement {
    /// A comment before or inside this field.
    Leading(TextRange),
    /// A comment following this field on the same line.
    SameLine(TextRange),
    /// A comment after the last field, on its own line or in a fieldless entry.
    Trailing,
}

/// Pair comments with fields in source order. The formatter uses the placement
/// when it sorts fields, and the linter uses the same field for a directive.
#[cfg(feature = "unstable")]
pub fn field_comments(
    entry: &SyntaxNode,
) -> impl Iterator<Item = (SyntaxNode, FieldCommentPlacement)> {
    let mut fields = fields(entry).map(|field| field.text_range()).peekable();
    let mut previous = None;
    let source = entry.text();
    let base = entry.text_range().start();

    entry
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::COMMENT)
        .map(move |comment| {
            let start = comment.text_range().start();
            while fields.peek().is_some_and(|field| field.end() <= start) {
                previous = fields.next();
            }
            let next = fields.peek().copied();
            let same_line = previous.filter(|field| {
                let gap = source.slice(TextRange::new(field.end() - base, start - base));
                !gap.contains_char('\n') && !gap.contains_char('\r')
            });
            let placement = match (next, same_line) {
                (Some(field), _) if field.contains(start) => FieldCommentPlacement::Leading(field),
                (_, Some(field)) => FieldCommentPlacement::SameLine(field),
                (Some(field), None) => FieldCommentPlacement::Leading(field),
                (None, None) => FieldCommentPlacement::Trailing,
            };
            (comment, placement)
        })
}

/// The name of a `FIELD` (the text of its `FIELD_NAME`), or `None` if absent.
pub fn field_name(field: &SyntaxNode) -> Option<String> {
    child::<FieldName>(field).and_then(|n| n.text())
}

/// The `VALUE` node of a `FIELD` (the right-hand side of `=`), or `None` if absent.
pub fn field_value(field: &SyntaxNode) -> Option<SyntaxNode> {
    child::<Value>(field).map(|v| v.syntax().clone())
}

/// A field `VALUE` as plain display text: the node text, trimmed, with one layer of
/// surrounding `{...}`/`"..."` removed and interior whitespace collapsed. Shared by the
/// LSP hover/completion cards and the semantic model's cached title/author facts.
pub fn value_text_cleaned(value: &SyntaxNode) -> String {
    let raw = value.text().to_string();
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .or_else(|| trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
        .unwrap_or(trimmed);
    inner.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The bare-macro *uses* inside a `VALUE`: each `LITERAL` piece whose single token is
/// a `WORD` (an unquoted, unbraced name) is an `@string` reference. A `LITERAL`
/// wrapping a `NUMBER` is a literal number, not a macro use, and is skipped. Yields
/// `(name, range)` with the range of the `LITERAL` piece.
pub fn value_macro_uses(value: &SyntaxNode) -> impl Iterator<Item = (String, TextRange)> {
    nodes::macro_uses_of(value)
}
