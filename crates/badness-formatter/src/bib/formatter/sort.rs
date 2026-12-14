//! Canonical field order for the BibTeX formatter.
//!
//! Field order is independent of entry-type validation, so a change to
//! required fields cannot rearrange a formatted entry.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::bib::syntax::SyntaxNode;
use badness_parser::unstable::bib_ast as ast;

// Keep related metadata together, including classic BibTeX spellings alongside
// their BibLaTeX equivalents, so every entry type has the same reading order.
const FIELD_ORDER: &[&str] = &[
    "title",
    "subtitle",
    "titleaddon",
    "shorttitle",
    "author",
    "shortauthor",
    "editor",
    "shorteditor",
    "editortype",
    "translator",
    "bookauthor",
    "journaltitle",
    "journal",
    "journalsubtitle",
    "shortjournal",
    "booktitle",
    "booksubtitle",
    "booktitleaddon",
    "maintitle",
    "mainsubtitle",
    "maintitleaddon",
    "eventtitle",
    "eventtitleaddon",
    "date",
    "year",
    "month",
    "day",
    "eventdate",
    "publisher",
    "institution",
    "school",
    "organization",
    "location",
    "address",
    "series",
    "volume",
    "volumes",
    "number",
    "issue",
    "edition",
    "version",
    "chapter",
    "part",
    "pages",
    "pagetotal",
    "eid",
    "doi",
    "eprint",
    "eprinttype",
    "archiveprefix",
    "eprintclass",
    "primaryclass",
    "isbn",
    "issn",
    "isrn",
    "url",
    "urldate",
    "type",
    "howpublished",
    "pubstate",
    "language",
    "langid",
    "note",
    "addendum",
    "abstract",
    "annotation",
    "annote",
    "keywords",
    "crossref",
    "xref",
    "xdata",
    "related",
    "relatedtype",
    "relatedstring",
    "file",
    "pdf",
];

static FIELD_RANKS: LazyLock<HashMap<&'static str, usize>> = LazyLock::new(|| {
    FIELD_ORDER
        .iter()
        .enumerate()
        .map(|(rank, &name)| (name, rank))
        .collect()
});

/// The `FIELD` children of `entry`, reordered into the shared title-first order.
/// Fields absent from [`FIELD_ORDER`] are alphabetized after the listed fields,
/// including in entries whose types are unknown.
///
/// The sort is **stable**, which is load-bearing: a repeated field name (two `note =`)
/// keeps its source order, so BibTeX's last/first-wins semantics are preserved.
pub(super) fn canonical_fields(entry: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut fields: Vec<SyntaxNode> = ast::fields(entry).collect();
    fields.sort_by_cached_key(|field| {
        let name = ast::field_name(field).unwrap_or_default().to_lowercase();
        match FIELD_RANKS.get(name.as_str()) {
            // Known field: group 0, ordered by its position in the canonical sequence.
            Some(&rank) => (0u8, rank, String::new()),
            // Unknown field: group 1, alphabetized by name.
            None => (1u8, 0usize, name),
        }
    });
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bib::parse;
    use crate::bib::semantic::builtin;
    use crate::bib::syntax::SyntaxKind;

    /// The first `ENTRY` node in a freshly parsed `src`.
    fn entry(src: &str) -> SyntaxNode {
        parse(src)
            .syntax()
            .descendants()
            .find(|n| n.kind() == SyntaxKind::ENTRY)
            .expect("an ENTRY node")
    }

    /// The lowercased field names of `entry` after canonical reordering.
    fn ordered_names(entry: &SyntaxNode) -> Vec<String> {
        canonical_fields(entry)
            .iter()
            .map(|f| ast::field_name(f).unwrap_or_default().to_lowercase())
            .collect()
    }

    #[test]
    fn fields_sorted_to_canonical_order() {
        let e = entry("@article{k, year = 2020, title = {T}, author = {A}}\n");
        assert_eq!(ordered_names(&e), ["title", "author", "year"]);
    }

    #[test]
    fn title_first_order_is_shared_by_all_entry_types() {
        for etype in builtin().entry_names().chain(["weirdtype"]) {
            let e = entry(&format!(
                "@{etype}{{k, url = {{U}}, date = {{2020}}, author = {{A}}, title = {{T}}}}\n"
            ));
            assert_eq!(
                ordered_names(&e),
                ["title", "author", "date", "url"],
                "field order differs for @{etype}"
            );
        }
    }

    #[test]
    fn unknown_fields_alphabetized_after_known() {
        let e = entry("@article{k, zzz = {z}, author = {A}, aaa = {a}}\n");
        assert_eq!(ordered_names(&e), ["author", "aaa", "zzz"]);
    }

    #[test]
    fn unknown_entry_type_uses_shared_order_and_alphabetical_tail() {
        let e = entry(
            "@weirdtype{k, charlie = {c}, Author = {A}, alpha = {a}, TITLE = {T}, bravo = {b}}\n",
        );
        assert_eq!(
            ordered_names(&e),
            ["title", "author", "alpha", "bravo", "charlie"]
        );
    }

    #[test]
    fn duplicate_field_names_keep_source_order() {
        let e = entry("@misc{k, note = {first}, title = {T}, NOTE = {second}}\n");
        let values: Vec<String> = canonical_fields(&e)
            .iter()
            .filter(|f| ast::field_name(f).is_some_and(|name| name.eq_ignore_ascii_case("note")))
            .map(|f| ast::field_value(f).unwrap().to_string())
            .collect();
        assert_eq!(values, ["{first}", "{second}"]);
    }
}
