//! Classify BibTeX completions from a syntax tree and byte offset. Keeping
//! this layer free of LSP types lets callers test completions on a parsed
//! buffer. The field database supplies entry and field names, and the
//! semantic model supplies in-file string macros alongside the built-in
//! month macros.

use rowan::{TextSize, TokenAtOffset};

use std::collections::HashSet;

use crate::bib::ast;
use crate::bib::semantic::{MONTH_MACROS, Model, RequiredField, builtin};
use crate::bib::syntax::{SyntaxKind, SyntaxNode, SyntaxToken};

/// What the cursor at a given offset is positioned to complete in a `.bib` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BibCompletionContext {
    /// Typing an entry-type word after `@` (the `@` stripped). `@art|`, `@|`.
    EntryType { prefix: String },
    /// A field-name position inside a regular entry body. `entry_type` is the
    /// enclosing entry's type, lowercased (`None` if unreadable). `present` is the
    /// set of field names already used in the entry (lowercased), so the candidate
    /// list can hide them.
    FieldName {
        entry_type: Option<String>,
        prefix: String,
        present: Vec<String>,
    },
    /// A bare word after `=` can reference an `@string` macro.
    ValueMacro { prefix: String },
    /// No completions in cite keys, delimited values, or prose.
    None,
}

/// Category used by the language server to assign the completion item kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BibCandidateKind {
    EntryType,
    FieldName,
    StringMacro,
}

/// A completion candidate before it becomes an `lsp_types::CompletionItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BibCompletionCandidate {
    pub label: String,
    pub kind: BibCandidateKind,
}

/// Classify what the cursor at byte `offset` is positioned to complete.
pub fn classify_bib_context(root: &SyntaxNode, offset: usize) -> BibCompletionContext {
    let offset = TextSize::new(offset.min(u32::MAX as usize) as u32);
    let (left, right) = match root.token_at_offset(offset) {
        TokenAtOffset::None => return BibCompletionContext::None,
        TokenAtOffset::Single(t) => (Some(t.clone()), Some(t)),
        TokenAtOffset::Between(l, r) => (Some(l), Some(r)),
    };

    for tok in [left.as_ref(), right.as_ref()].into_iter().flatten() {
        if let Some(ctx) = word_context(tok, offset) {
            return ctx;
        }
    }
    for tok in [left.as_ref(), right.as_ref()].into_iter().flatten() {
        if let Some(ctx) = empty_context(tok, offset) {
            return ctx;
        }
    }
    BibCompletionContext::None
}

/// Use the word's parent to distinguish entry types, field names, and macro
/// references. A cursor at the word's end still edits that word.
fn word_context(token: &SyntaxToken, offset: TextSize) -> Option<BibCompletionContext> {
    if token.kind() != SyntaxKind::WORD {
        return None;
    }
    let range = token.text_range();
    if offset <= range.start() || offset > range.end() {
        return None;
    }
    let rel = usize::from(offset - range.start());
    let prefix = token.text().get(..rel).unwrap_or(token.text()).to_string();
    let parent = token.parent()?;
    match parent.kind() {
        SyntaxKind::ENTRY_TYPE => Some(BibCompletionContext::EntryType { prefix }),
        SyntaxKind::FIELD_NAME => {
            let entry = enclosing_entry(token)?;
            // Reserved entry forms have no field names from the data model.
            if entry.kind() != SyntaxKind::ENTRY {
                return None;
            }
            let field = parent.parent();
            Some(BibCompletionContext::FieldName {
                entry_type: ast::entry_type(&entry).map(|t| t.to_lowercase()),
                prefix,
                present: present_field_names(&entry, field.as_ref()),
            })
        }
        // Only bare values can be macro references. Delimited values are literal text.
        SyntaxKind::LITERAL if parent.parent().map(|p| p.kind()) == Some(SyntaxKind::VALUE) => {
            Some(BibCompletionContext::ValueMacro { prefix })
        }
        _ => None,
    }
}

/// A context at an *empty* position (no word typed yet): just after `@`, at a fresh
/// value (just after `=`), or at a fresh field name (just after a `,`).
fn empty_context(token: &SyntaxToken, offset: TextSize) -> Option<BibCompletionContext> {
    if token.kind() == SyntaxKind::AT
        && offset == token.text_range().end()
        && token.parent().is_some_and(|p| is_entry_node(p.kind()))
    {
        return Some(BibCompletionContext::EntryType {
            prefix: String::new(),
        });
    }

    let entry = enclosing_entry(token)?;
    // Look past whitespace to the punctuation that introduces a value or field.
    match last_significant_kind_before(&entry, offset)? {
        SyntaxKind::EQ => Some(BibCompletionContext::ValueMacro {
            prefix: String::new(),
        }),
        SyntaxKind::COMMA if entry.kind() == SyntaxKind::ENTRY => {
            Some(BibCompletionContext::FieldName {
                entry_type: ast::entry_type(&entry).map(|t| t.to_lowercase()),
                prefix: String::new(),
                present: present_field_names(&entry, None),
            })
        }
        _ => None,
    }
}

fn is_entry_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::ENTRY
            | SyntaxKind::STRING_ENTRY
            | SyntaxKind::PREAMBLE_ENTRY
            | SyntaxKind::COMMENT_ENTRY
    )
}

fn enclosing_entry(token: &SyntaxToken) -> Option<SyntaxNode> {
    token
        .parent()?
        .ancestors()
        .find(|n| is_entry_node(n.kind()))
}

fn last_significant_kind_before(entry: &SyntaxNode, offset: TextSize) -> Option<SyntaxKind> {
    entry
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| {
            !matches!(t.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE)
                && t.text_range().end() <= offset
        })
        .last()
        .map(|t| t.kind())
}

/// The lowercased field names already present in `entry`, excluding `exclude` (the
/// field the cursor is editing, so a partially-typed name does not hide itself).
fn present_field_names(entry: &SyntaxNode, exclude: Option<&SyntaxNode>) -> Vec<String> {
    let mut names = Vec::new();
    for field in ast::fields(entry) {
        if let Some(ex) = exclude
            && &field == ex
        {
            continue;
        }
        if let Some(name) = ast::field_name(&field) {
            names.push(name.to_lowercase());
        }
    }
    names
}

/// Build candidates for a bib `context`. [`BibCompletionContext::None`] yields none.
pub fn bib_candidates(
    context: &BibCompletionContext,
    model: &Model,
) -> Vec<BibCompletionCandidate> {
    match context {
        BibCompletionContext::EntryType { prefix } => entry_type_candidates(prefix),
        BibCompletionContext::FieldName {
            entry_type,
            prefix,
            present,
        } => field_name_candidates(entry_type.as_deref(), prefix, present),
        BibCompletionContext::ValueMacro { prefix } => value_macro_candidates(model, prefix),
        BibCompletionContext::None => Vec::new(),
    }
}

/// Add `@string`, `@comment`, and `@preamble` because the field database
/// describes only regular entry types.
fn entry_type_candidates(prefix: &str) -> Vec<BibCompletionCandidate> {
    const RESERVED: [&str; 3] = ["string", "comment", "preamble"];
    let prefix = prefix.to_lowercase();
    let mut names: Vec<String> = builtin()
        .entry_names()
        .chain(RESERVED)
        .filter(|name| name.starts_with(&prefix))
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    candidates(names, BibCandidateKind::EntryType)
}

/// Fall back to global field names for unknown entry types so custom
/// types still get suggestions. Exclude fields already present.
fn field_name_candidates(
    entry_type: Option<&str>,
    prefix: &str,
    present: &[String],
) -> Vec<BibCompletionCandidate> {
    let prefix = prefix.to_lowercase();
    let present: HashSet<&str> = present.iter().map(String::as_str).collect();
    let db = builtin();
    let mut names: Vec<String> = match entry_type.and_then(|t| db.entry(t)) {
        Some(sig) => required_field_names(&sig.required)
            .chain(sig.optional.iter().map(smol_str::SmolStr::as_str))
            .map(str::to_string)
            .collect(),
        None => db.field_names().map(str::to_string).collect(),
    };
    names.retain(|name| name.starts_with(&prefix) && !present.contains(name.as_str()));
    names.sort();
    names.dedup();
    candidates(names, BibCandidateKind::FieldName)
}

fn value_macro_candidates(model: &Model, prefix: &str) -> Vec<BibCompletionCandidate> {
    let prefix = prefix.to_lowercase();
    let mut names: Vec<String> = model
        .string_defs()
        .iter()
        .map(|def| def.name.to_string())
        .chain(MONTH_MACROS.iter().map(|m| (*m).to_string()))
        .filter(|name| name.starts_with(&prefix))
        .collect();
    names.sort();
    names.dedup();
    candidates(names, BibCandidateKind::StringMacro)
}

/// Flatten a `required` list into its constituent field names (both members of an
/// `OneOf` alternative are offered).
fn required_field_names(required: &[RequiredField]) -> impl Iterator<Item = &str> {
    required
        .iter()
        .flat_map(|req| match req {
            RequiredField::One(name) => std::slice::from_ref(name),
            RequiredField::OneOf(names) => names.as_slice(),
        })
        .map(smol_str::SmolStr::as_str)
}

fn candidates(names: Vec<String>, kind: BibCandidateKind) -> Vec<BibCompletionCandidate> {
    names
        .into_iter()
        .map(|label| BibCompletionCandidate { label, kind })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bib::parse;

    fn root(src: &str) -> SyntaxNode {
        parse(src).syntax()
    }

    fn at(src: &str, needle: &str) -> usize {
        src.find(needle).expect("needle present") + needle.len()
    }

    fn classify(src: &str, offset: usize) -> BibCompletionContext {
        classify_bib_context(&root(src), offset)
    }

    fn cands(src: &str, offset: usize) -> Vec<String> {
        let tree = root(src);
        let ctx = classify_bib_context(&tree, offset);
        let model = Model::build(&tree);
        bib_candidates(&ctx, &model)
            .into_iter()
            .map(|c| c.label)
            .collect()
    }

    #[test]
    fn entry_type_prefix_classified() {
        let src = "@art";
        assert_eq!(
            classify(src, at(src, "@art")),
            BibCompletionContext::EntryType {
                prefix: "art".to_string()
            }
        );
    }

    #[test]
    fn lone_at_offers_entry_types() {
        let src = "@";
        assert_eq!(
            classify(src, at(src, "@")),
            BibCompletionContext::EntryType {
                prefix: String::new()
            }
        );
        let got = cands(src, at(src, "@"));
        assert!(got.contains(&"article".to_string()), "{got:?}");
    }

    #[test]
    fn entry_type_candidates_prefix_filtered() {
        let src = "@inpro";
        let got = cands(src, at(src, "@inpro"));
        assert!(got.contains(&"inproceedings".to_string()), "{got:?}");
        assert!(got.iter().all(|n| n.starts_with("inpro")), "{got:?}");
    }

    #[test]
    fn reserved_types_offered() {
        let src = "@s";
        let got = cands(src, at(src, "@s"));
        assert!(got.contains(&"string".to_string()), "{got:?}");
    }

    #[test]
    fn field_name_in_entry_classified() {
        let src = "@article{k, au}\n";
        assert_eq!(
            classify(src, at(src, "@article{k, au")),
            BibCompletionContext::FieldName {
                entry_type: Some("article".to_string()),
                prefix: "au".to_string(),
                present: Vec::new(),
            }
        );
    }

    #[test]
    fn field_candidates_scoped_to_type() {
        let src = "@article{k, au}\n";
        let got = cands(src, at(src, "@article{k, au"));
        assert!(got.contains(&"author".to_string()), "{got:?}");
        assert!(got.iter().all(|n| n.starts_with("au")), "{got:?}");
    }

    #[test]
    fn field_name_empty_after_comma() {
        let src = "@article{k, }\n";
        let got = cands(src, at(src, "@article{k, "));
        assert!(got.contains(&"author".to_string()), "{got:?}");
        assert!(got.contains(&"title".to_string()), "{got:?}");
    }

    #[test]
    fn field_candidates_exclude_present() {
        let src = "@article{k, author = {x}, au}\n";
        let got = cands(src, at(src, "author = {x}, au"));
        assert!(!got.contains(&"author".to_string()), "{got:?}");
    }

    #[test]
    fn field_candidates_unknown_type_fallback() {
        let src = "@bogustype{k, au}\n";
        let got = cands(src, at(src, "@bogustype{k, au"));
        // Falls back to the global field set, which includes `author`.
        assert!(got.contains(&"author".to_string()), "{got:?}");
    }

    #[test]
    fn post_open_brace_is_key_not_field() {
        let src = "@article{}\n";
        assert_eq!(
            classify(src, at(src, "@article{")),
            BibCompletionContext::None
        );
    }

    #[test]
    fn string_entry_name_not_field() {
        let src = "@string{na}\n";
        assert_eq!(
            classify(src, at(src, "@string{na")),
            BibCompletionContext::None
        );
    }

    #[test]
    fn value_macro_after_eq() {
        let src = "@article{k, journal = }\n";
        assert_eq!(
            classify(src, at(src, "journal = ")),
            BibCompletionContext::ValueMacro {
                prefix: String::new()
            }
        );
    }

    #[test]
    fn value_macro_bare_word() {
        let src = "@article{k, publisher = els}\n";
        assert_eq!(
            classify(src, at(src, "publisher = els")),
            BibCompletionContext::ValueMacro {
                prefix: "els".to_string()
            }
        );
    }

    #[test]
    fn value_macro_candidates_include_months_and_defs() {
        let src = "@string{els = {Elsevier}}\n@article{k, publisher = e}\n";
        let got = cands(src, at(src, "publisher = e"));
        assert!(got.contains(&"els".to_string()), "{got:?}");

        let src = "@article{k, month = j}\n";
        let got = cands(src, at(src, "month = j"));
        assert!(got.contains(&"jan".to_string()), "{got:?}");
        assert!(got.contains(&"jun".to_string()), "{got:?}");
    }

    #[test]
    fn value_in_braces_not_macro() {
        let src = "@article{k, title = {els}}\n";
        assert_eq!(
            classify(src, at(src, "title = {els")),
            BibCompletionContext::None
        );
    }

    #[test]
    fn number_value_not_macro() {
        let src = "@article{k, year = 20}\n";
        assert_eq!(
            classify(src, at(src, "year = 20")),
            BibCompletionContext::None
        );
    }
}
