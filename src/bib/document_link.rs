//! Offer editor links for literal `doi` and `url` field values. Resolve
//! bare DOIs under `https://doi.org/` and link URLs with an HTTP or HTTPS
//! scheme. Computing targets from literal text keeps this pass independent
//! of string expansion and network access.

use rowan::{TextRange, TextSize};

use crate::bib::ast::{field_name, field_value};
use crate::bib::syntax::{SyntaxKind, SyntaxNode};

/// An absolute URL and the source range the editor underlines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BibLink {
    /// Byte range of the value text (delimiters excluded, whitespace trimmed) to
    /// underline.
    pub range: TextRange,
    pub target: String,
}

/// Collect the `doi`/`url` links in `root`, in source order.
pub fn document_links(root: &SyntaxNode) -> Vec<BibLink> {
    let mut links = Vec::new();
    for field in root
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::FIELD)
    {
        let Some(name) = field_name(&field) else {
            continue;
        };
        let Some(kind) = LinkField::classify(&name) else {
            continue;
        };
        let Some(value) = field_value(&field) else {
            continue;
        };
        let Some((inner, range)) = single_delimited_value(&value) else {
            continue;
        };
        if let Some(target) = kind.target(&inner) {
            links.push(BibLink { range, target });
        }
    }
    links
}

#[derive(Clone, Copy)]
enum LinkField {
    Doi,
    Url,
}

impl LinkField {
    fn classify(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "doi" => Some(Self::Doi),
            "url" => Some(Self::Url),
            _ => None,
        }
    }

    fn target(self, value: &str) -> Option<String> {
        match self {
            // Normalize resolver URLs and the `doi:` prefix to a bare DOI first.
            Self::Doi => {
                let doi = value
                    .trim_start_matches("https://doi.org/")
                    .trim_start_matches("http://doi.org/")
                    .trim_start_matches("https://dx.doi.org/")
                    .trim_start_matches("http://dx.doi.org/")
                    .trim_start_matches("doi:")
                    .trim();
                // Require the DOI prefix and reject whitespace so prose does not
                // turn into a resolver URL.
                (doi.starts_with("10.") && !doi.contains(char::is_whitespace))
                    .then(|| format!("https://doi.org/{doi}"))
            }
            Self::Url => (value.starts_with("http://") || value.starts_with("https://"))
                .then(|| value.to_owned()),
        }
    }
}

/// Return the trimmed contents and source range of one delimited value.
/// Bare macros and concatenations can require expansion to yield a URL.
fn single_delimited_value(value: &SyntaxNode) -> Option<(String, TextRange)> {
    let mut pieces = value.children();
    let piece = pieces.next()?;
    if pieces.next().is_some() {
        return None;
    }
    let (open, close) = match piece.kind() {
        SyntaxKind::BRACE_GROUP => ('{', '}'),
        SyntaxKind::QUOTED => ('"', '"'),
        _ => return None,
    };
    let text = piece.to_string();
    let inner = text.strip_prefix(open)?.strip_suffix(close)?;
    let lead = inner.len() - inner.trim_start().len();
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return None;
    }
    let start = usize::from(piece.text_range().start()) + open.len_utf8() + lead;
    let range = TextRange::at(
        TextSize::new(start as u32),
        TextSize::new(trimmed.len() as u32),
    );
    Some((trimmed.to_owned(), range))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bib::parse;

    fn links_of(src: &str) -> Vec<BibLink> {
        document_links(&parse(src).syntax())
    }

    /// The source substring each link underlines, paired with its target.
    fn spans(src: &str) -> Vec<(&str, String)> {
        links_of(src)
            .into_iter()
            .map(|link| (&src[link.range], link.target))
            .collect()
    }

    #[test]
    fn doi_becomes_resolver_link() {
        let src = "@article{k, doi = {10.1000/xyz}}\n";
        assert_eq!(
            spans(src),
            vec![("10.1000/xyz", "https://doi.org/10.1000/xyz".to_owned())]
        );
    }

    #[test]
    fn quoted_url_is_linked_verbatim() {
        let src = "@misc{k, url = \"https://example.com/a\"}\n";
        assert_eq!(
            spans(src),
            vec![("https://example.com/a", "https://example.com/a".to_owned())]
        );
    }

    #[test]
    fn doi_field_name_is_case_insensitive() {
        let src = "@article{k, DOI = {10.5/AB}}\n";
        assert_eq!(
            spans(src),
            vec![("10.5/AB", "https://doi.org/10.5/AB".to_owned())]
        );
    }

    #[test]
    fn doi_resolver_prefix_is_stripped() {
        let src = "@article{k, doi = {https://doi.org/10.1/x}}\n";
        assert_eq!(
            spans(src),
            vec![(
                "https://doi.org/10.1/x",
                "https://doi.org/10.1/x".to_owned()
            )]
        );
    }

    #[test]
    fn doi_colon_prefix_is_stripped() {
        let src = "@article{k, doi = {doi:10.1/x}}\n";
        assert_eq!(
            spans(src),
            vec![("doi:10.1/x", "https://doi.org/10.1/x".to_owned())]
        );
    }

    #[test]
    fn non_doi_value_is_not_linked() {
        assert!(links_of("@article{k, doi = {see the website}}\n").is_empty());
    }

    #[test]
    fn non_http_url_is_not_linked() {
        assert!(links_of("@misc{k, url = {example.com}}\n").is_empty());
    }

    #[test]
    fn bare_macro_value_is_skipped() {
        // `url = homepage` is an `@string` reference, not the literal URL text.
        assert!(links_of("@misc{k, url = homepage}\n").is_empty());
    }

    #[test]
    fn concatenated_value_is_skipped() {
        assert!(links_of("@misc{k, url = base # {/path}}\n").is_empty());
    }

    #[test]
    fn empty_value_is_skipped() {
        assert!(links_of("@misc{k, url = {}}\n").is_empty());
    }

    #[test]
    fn surrounding_whitespace_is_trimmed_from_span() {
        let src = "@misc{k, url = { https://x.io }}\n";
        assert_eq!(
            spans(src),
            vec![("https://x.io", "https://x.io".to_owned())]
        );
    }

    #[test]
    fn other_fields_yield_no_links() {
        assert!(links_of("@article{k, title = {A}, year = 2020}\n").is_empty());
    }
}
