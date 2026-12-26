//! Conservative prose region reparse.
//!
//! A horizontal spacing edit can split or join ordinary words inside a paragraph
//! by relexing just those words. Wider edits can reparse one top-level paragraph
//! or two adjacent paragraphs and their blank-line seam. For those edits a
//! faithfulness parse must reproduce the old fragment under the base parse's
//! exact context. Only direct prose leaves or root trivia may change.

use rowan::{Direction, GreenNode, GreenToken, NodeOrToken, TextRange};

use crate::parser::core::{SyntaxError, parse_fragment_with_ctx};
use crate::parser::grammar::ENDINPUT_CMD;
use crate::parser::lexer::lex_with;
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};

use super::leaf::{context_admits, shifted_errors};
use super::{Edit, ReparseBase, ReparseTier, Reparsed, finish};

type GreenElement = NodeOrToken<GreenNode, GreenToken>;

/// Reparse one or two top-level paragraphs.
pub(super) fn reparse_region(
    base: &ReparseBase<'_>,
    edit: &Edit,
    new_text: &str,
) -> Option<Reparsed> {
    reparse_paragraph_seam(base, edit, new_text)
        .or_else(|| reparse_one_paragraph(base, edit, new_text))
}

/// Relex the one word split by an inserted space, or the two words joined by
/// deleting the gap between them. The enclosing paragraph can be nested in a
/// prose environment, including `document`.
pub(super) fn reparse_word_spacing(
    base: &ReparseBase<'_>,
    edit: &Edit,
    new_text: &str,
) -> Option<Reparsed> {
    const MAX_BYTES: usize = 1024;
    if base.config.dtx {
        return None;
    }
    let split = edit.range.is_empty();
    let spacing = match (split, edit.insert.is_empty()) {
        (true, false) => edit.insert.as_str(),
        (false, true) => &base.text[edit.range.clone()],
        _ => return None,
    };
    if spacing.len() > MAX_BYTES || !spacing.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
        return None;
    }

    use SyntaxKind::{WHITESPACE, WORD};
    let edit_range = TextRange::new(
        edit.range.start.try_into().ok()?,
        edit.range.end.try_into().ok()?,
    );
    // At an insertion, use the covering lookup and require a strict interior
    // offset. Looking up both adjacent tokens can walk a wide sibling list.
    let leaf = base.syntax().covering_element(edit_range).into_token()?;
    let leaf_range = leaf.text_range();
    let (first, last, expected): (_, _, &[_]) = if split {
        if edit_range.start() == leaf_range.start() || edit_range.end() == leaf_range.end() {
            return None;
        }
        (leaf.clone(), leaf, &[WORD, WHITESPACE, WORD])
    } else {
        if leaf.kind() != WHITESPACE || leaf_range != edit_range {
            return None;
        }
        (
            leaf.prev_sibling_or_token()?.into_token()?,
            leaf.next_sibling_or_token()?.into_token()?,
            &[WORD],
        )
    };

    let paragraph = first.parent()?;
    if paragraph.kind() != SyntaxKind::PARAGRAPH
        || !paragraph.ancestors().all(|node| {
            matches!(
                node.kind(),
                SyntaxKind::PARAGRAPH | SyntaxKind::ENVIRONMENT | SyntaxKind::ROOT
            )
        })
    {
        return None;
    }
    let range = first.text_range().cover(last.text_range());
    let start = usize::from(range.start());
    let end = usize::from(range.end()).checked_add_signed(edit.delta())?;
    if usize::from(range.len()) > MAX_BYTES || end.checked_sub(start)? > MAX_BYTES {
        return None;
    }

    // A multi-scalar alphabetic WORD contains no active short-verb delimiter
    // (the lexer isolates such delimiters). Spaces and tabs cannot open a capture.
    // Changing only horizontal space keeps every newline and structural spelling.
    if !plain_word(&first) || !plain_word(&last) {
        return None;
    }
    // Keep an unchanged word and a horizontal gap at each join. The left word
    // also stops preceding arguments, including expl3's single-scalar slots.
    // The run stays inside the paragraph and cannot change its wrapper or expose
    // a token from outside the splice to attachment or recovery.
    word_across_gap(&first, Direction::Prev)?;
    word_across_gap(&last, Direction::Next)?;
    context_admits(&first, &first)?;

    let tokens = lex_with(new_text.get(start..end)?, base.ctx, base.config);
    if !tokens
        .iter()
        .map(|token| token.kind)
        .eq(expected.iter().copied())
    {
        return None;
    }
    let errors = shifted_errors(base.errors, range, edit)?;
    let replacement = tokens
        .into_iter()
        .map(|token| NodeOrToken::Token(GreenToken::new(token.kind.into(), &token.text)));
    let green = paragraph
        .green()
        .splice_children(first.index()..=last.index(), replacement);
    finish(
        paragraph.replace_with(green),
        errors,
        ReparseTier::Region,
        base,
        new_text,
    )
}

fn plain_word(token: &SyntaxToken) -> bool {
    let text = token.text();
    token.kind() == SyntaxKind::WORD
        && text.chars().nth(1).is_some()
        && text.chars().all(char::is_alphabetic)
}

fn word_across_gap(word: &SyntaxToken, direction: Direction) -> Option<SyntaxToken> {
    let mut siblings = word.siblings_with_tokens(direction).skip(1);
    if siblings.next()?.kind() != SyntaxKind::WHITESPACE {
        return None;
    }
    let anchor = siblings.next()?.into_token()?;
    plain_word(&anchor).then_some(anchor)
}

fn reparse_one_paragraph(base: &ReparseBase<'_>, edit: &Edit, new_text: &str) -> Option<Reparsed> {
    let root = base.syntax();
    let paragraph = root.children().find(|node| {
        if node.kind() != SyntaxKind::PARAGRAPH {
            return false;
        }
        let range = node.text_range();
        let start = usize::from(range.start());
        let end = usize::from(range.end());
        edit.range.start >= start && edit.range.end <= end
    })?;

    let range = paragraph.text_range();
    let start = usize::from(range.start());
    let end = usize::from(range.end());

    // This tier exists for edits a one-leaf tier cannot express. Every touched
    // token must be a direct prose child: crossing a nested command or group could
    // alter a definition scan or a forward gate, even if the inserted bytes look
    // harmless in isolation.
    let touched: Vec<_> = paragraph
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| {
            let token = token.text_range();
            usize::from(token.start()) < edit.range.end
                && usize::from(token.end()) > edit.range.start
        })
        .collect();
    if edit.range.is_empty()
        || touched.len() < 2
        || touched.iter().any(|token| {
            token.parent().as_ref() != Some(&paragraph)
                || !matches!(
                    token.kind(),
                    SyntaxKind::WORD | SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE
                )
        })
    {
        return None;
    }

    let old = paragraph_source(base.text, start..end)?;
    let local = Edit {
        range: edit.range.start.checked_sub(start)?..edit.range.end.checked_sub(start)?,
        insert: edit.insert.clone(),
    };
    let new = local.apply(old);

    // These are precisely the inserted surface characters whose classification
    // may depend on TeX/expl3/package lexer state or which can open structure.
    if !inert_insert(&edit.insert) {
        return None;
    }

    // Faithfulness is the entry-context proof: if a mode established before this
    // paragraph matters to its bytes, a fresh fragment parse will not reproduce
    // the paragraph and the tier refuses. Unchanged commands inside the fragment
    // then make the lexer exit state change by exactly the same transitions.
    let old_parsed = parse_fragment_with_ctx(old, base.ctx, base.config, base.implicit_expl);
    if !old_parsed.errors.is_empty() {
        return None;
    }
    let old_fragment = only_paragraph(&old_parsed.syntax())?;
    if old_fragment.green() != paragraph.green() {
        return None;
    }

    let parsed = parse_fragment_with_ctx(&new, base.ctx, base.config, base.implicit_expl);
    if !parsed.errors.is_empty() {
        return None;
    }
    let replacement = only_paragraph(&parsed.syntax())?;

    let errors = shifted_errors(base.errors, range, edit)?;
    let green = paragraph.replace_with(replacement.green().to_owned());
    finish(green, errors, ReparseTier::Region, base, new_text)
}

/// Reparse two paragraphs and the blank-line seam between them.
///
/// The unchanged outer seams keep paragraph-anchored gates outside the fragment
/// unaffected. Gates without paragraph anchors cannot change because the edit may
/// touch only root trivia and inserts no structural spelling.
fn reparse_paragraph_seam(base: &ReparseBase<'_>, edit: &Edit, new_text: &str) -> Option<Reparsed> {
    if base.config.dtx || edit.range.is_empty() || !inert_insert(&edit.insert) {
        return None;
    }

    let root = base.syntax();
    let elements: Vec<SyntaxElement> = root.children_with_tokens().collect();
    let touched: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter_map(|(i, element)| {
            let range = element.text_range();
            (usize::from(range.start()) < edit.range.end
                && usize::from(range.end()) > edit.range.start)
                .then_some(i)
        })
        .collect();
    if touched.len() < 2
        || touched.iter().any(|&i| {
            !matches!(
                elements[i].kind(),
                SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE
            )
        })
    {
        return None;
    }

    let seam_first = *touched.first()?;
    let seam_last = *touched.last()?;
    let first = (0..seam_first)
        .rev()
        .find(|&i| elements[i].kind() == SyntaxKind::PARAGRAPH)?;
    let last =
        (seam_last + 1..elements.len()).find(|&i| elements[i].kind() == SyntaxKind::PARAGRAPH)?;
    if elements[first + 1..last]
        .iter()
        .any(|element| !matches!(element.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE))
    {
        return None;
    }

    let range = rowan::TextRange::new(
        elements[first].text_range().start(),
        elements[last].text_range().end(),
    );
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let old = paragraph_source(base.text, start..end)?;
    let local = Edit {
        range: edit.range.start.checked_sub(start)?..edit.range.end.checked_sub(start)?,
        insert: edit.insert.clone(),
    };
    let new = local.apply(old);

    let old_green: Vec<GreenElement> = base
        .green
        .children()
        .skip(first)
        .take(last - first + 1)
        .map(|element| element.to_owned())
        .collect();
    let expected = GreenNode::new(SyntaxKind::ROOT.into(), old_green);
    let old_parsed = parse_fragment_with_ctx(old, base.ctx, base.config, base.implicit_expl);
    if old_parsed.green != expected || !old_parsed.errors.is_empty() {
        return None;
    }

    let parsed = parse_fragment_with_ctx(&new, base.ctx, base.config, base.implicit_expl);
    let errors = replaced_errors(base.errors, range, &parsed.errors, edit)?;
    let replacement: Vec<GreenElement> = parsed
        .green
        .children()
        .map(|element| element.to_owned())
        .collect();
    let mut children =
        Vec::with_capacity(base.green.children().len() - (last - first + 1) + replacement.len());
    children.extend(
        base.green
            .children()
            .take(first)
            .map(|element| element.to_owned()),
    );
    children.extend(replacement);
    children.extend(
        base.green
            .children()
            .skip(last + 1)
            .map(|element| element.to_owned()),
    );
    let green = GreenNode::new(SyntaxKind::ROOT.into(), children);
    finish(green, errors, ReparseTier::Region, base, new_text)
}

pub(super) fn replaced_errors(
    errors: &[SyntaxError],
    old_range: rowan::TextRange,
    replacement: &[SyntaxError],
    edit: &Edit,
) -> Option<Vec<SyntaxError>> {
    let start = usize::from(old_range.start());
    let end = usize::from(old_range.end());
    let mut out = Vec::with_capacity(errors.len() + replacement.len());
    for error in errors {
        if error.end <= start {
            out.push(error.clone());
        } else if error.start < end {
            return None;
        }
    }
    out.extend(replacement.iter().map(|error| SyntaxError {
        message: error.message.clone(),
        start: error.start + start,
        end: error.end + start,
    }));
    for error in errors.iter().filter(|error| error.start >= end) {
        out.push(SyntaxError {
            message: error.message.clone(),
            start: error.start.checked_add_signed(edit.delta())?,
            end: error.end.checked_add_signed(edit.delta())?,
        });
    }
    Some(out)
}

/// A prose edit can move a physical line ending across live tokens after
/// `\endinput`. Only the whole-file grammar knows that boundary.
fn paragraph_source(text: &str, range: std::ops::Range<usize>) -> Option<&str> {
    text.get(range).filter(|src| !src.contains(ENDINPUT_CMD))
}

fn only_paragraph(root: &SyntaxNode) -> Option<SyntaxNode> {
    let mut elements = root.children_with_tokens();
    let paragraph = elements.next()?.into_node()?;
    (paragraph.kind() == SyntaxKind::PARAGRAPH && elements.next().is_none()).then_some(paragraph)
}

fn inert_insert(text: &str) -> bool {
    !text.chars().any(|c| {
        matches!(
            c,
            '\\' | '{' | '}' | '[' | ']' | '$' | '&' | '#' | '^' | '_' | '%' | '~' | ':' | '@'
        )
    })
}

#[cfg(test)]
mod tests {
    use crate::declarations::ResolvedDeclarations;
    use crate::parser::core::parse_with_declarations_resolved;
    use crate::parser::lexer::LatexFlavor;

    use super::*;

    fn assert_region(text: &str, range: std::ops::Range<usize>, insert: &str) {
        let declared = ResolvedDeclarations::default();
        let (parse, ctx) = parse_with_declarations_resolved(text, LatexFlavor::Document, &declared);
        let base = ReparseBase::from_parts(
            text,
            &parse.green,
            &parse.errors,
            &ctx,
            LatexFlavor::Document.into(),
            &declared,
        );
        let edit = Edit {
            range,
            insert: insert.into(),
        };
        let new_text = edit.apply(text);
        let out = reparse_region(&base, &edit, &new_text).expect("region should splice");
        assert_eq!(out.tier, ReparseTier::Region);
    }

    #[test]
    fn replaces_a_multi_token_span_in_one_paragraph() {
        assert_region(
            "alpha beta gamma.\n\nnext paragraph.\n",
            6..16,
            "better words",
        );
    }

    #[test]
    fn handles_crlf_around_the_paragraph_without_inspecting_literal_seams() {
        assert_region(
            "alpha beta gamma.\r\n\r\nnext paragraph.\r\n",
            6..16,
            "better words",
        );
    }

    #[test]
    fn unchanged_commands_may_share_the_paragraph() {
        assert_region(
            "alpha beta and \\emph{nested words} after gamma delta.\n",
            6..14,
            "better prose",
        );
    }

    #[test]
    fn deleting_a_blank_line_merges_adjacent_paragraphs() {
        assert_region("alpha beta.\n\ngamma delta.\n", 11..13, " ");
    }

    #[test]
    fn refuses_stateful_or_structural_text() {
        let declared = ResolvedDeclarations::default();
        let text = "alpha \\emph{beta} gamma.\n";
        let (parse, ctx) = parse_with_declarations_resolved(text, LatexFlavor::Document, &declared);
        let base = ReparseBase::from_parts(
            text,
            &parse.green,
            &parse.errors,
            &ctx,
            LatexFlavor::Document.into(),
            &declared,
        );
        let edit = Edit {
            range: 3..20,
            insert: "plain".into(),
        };
        assert!(reparse_region(&base, &edit, &edit.apply(text)).is_none());
    }

    #[test]
    fn faithfulness_refuses_a_paragraph_whose_entry_mode_is_not_reproduced() {
        let declared = ResolvedDeclarations::default();
        let text = "\\ExplSyntaxOn\n\nalpha_beta gamma delta.\n";
        let (parse, ctx) = parse_with_declarations_resolved(text, LatexFlavor::Document, &declared);
        let base = ReparseBase::from_parts(
            text,
            &parse.green,
            &parse.errors,
            &ctx,
            LatexFlavor::Document.into(),
            &declared,
        );
        let edit = Edit {
            range: 26..37,
            insert: "better prose".into(),
        };
        assert!(reparse_region(&base, &edit, &edit.apply(text)).is_none());
    }
}
