//! Layout for the tasks package's positional column count and item markers.
//! Both are represented as ordinary body text by the parser.

use super::{
    FlatItem, Ir, ListItem, SyntaxElement, SyntaxKind, flat_element, is_collapsible_trivia,
};

/// Peel the optional column count from the body stream. Keep any comment
/// barriers in their original order, including a comment trailing the count.
pub(super) fn header(flat: &[FlatItem], lifted_comment: bool) -> Option<(usize, Ir)> {
    let source = flat.iter().map_while(flat_element);
    let start = source.clone().take_while(|element| is_gap(element)).count();
    let mut columns = source.clone().skip(start);
    if !columns
        .next()
        .is_some_and(|element| starts_with(element, "("))
    {
        // A paragraph break can stop xparse from taking an optional argument.
        // Keep that boundary if reflow could expose a body prefix as a slot.
        let next = flat.iter().enumerate().find_map(|(index, item)| {
            flat_element(item)
                .filter(|element| !is_gap(element))
                .map(|element| (index, element))
        });
        if let Some((index, element)) = next
            && (starts_with(element, "(") || starts_with(element, "["))
            && flat[..index]
                .iter()
                .any(|item| matches!(item, FlatItem::Blank))
        {
            return None;
        }
        return Some((0, Ir::Nil));
    }

    let end = start + delimited_len(source.clone().skip(start), "(", ')', true)?;
    let comment_end = source
        .clone()
        .skip(end)
        .enumerate()
        .find(|(_, element)| element.kind() != SyntaxKind::WHITESPACE)
        .filter(|(_, element)| is_comment(element))
        .map_or(end, |(offset, _)| end + offset + 1);
    let preserve_gap = lifted_comment || source.clone().take(start).any(is_comment);
    let text_start = if preserve_gap { 0 } else { start };
    let text = source
        .skip(text_start)
        .take(comment_end - text_start)
        .map(ToString::to_string)
        .collect::<String>();
    Some((comment_end, Ir::verbatim(text)))
}

/// Read the marker across the command's greedily attached children and its
/// following siblings. A control word ignores the preceding gap to a modifier
/// or label. After a modifier or span, the package peeks at the very next TeX
/// token, so a space there must stay semantically distinct from a glued label.
pub(super) fn item(element: &SyntaxElement, following: &[FlatItem]) -> Option<(ListItem, usize)> {
    let command = element.as_node()?;
    let mut children = command.children_with_tokens();
    let mut doc_lines = Vec::new();
    let head = loop {
        let child = children.next()?;
        match child.kind() {
            SyntaxKind::CONTROL_WORD => break child.to_string(),
            SyntaxKind::DOC_COMMENT => {
                doc_lines.extend(
                    child
                        .as_node()?
                        .children_with_tokens()
                        .filter_map(SyntaxElement::into_token)
                        .filter(|token| token.kind() == SyntaxKind::COMMENT)
                        .map(|token| token.text().to_string()),
                );
            }
            _ => {}
        }
    };
    let attached: Vec<_> = children.collect();
    let tail = attached
        .iter()
        .chain(following.iter().map_while(flat_element));
    let start = tail.clone().take_while(|element| is_gap(element)).count();
    let mut end = start;

    if let Some(first) = tail.clone().nth(start) {
        if starts_with(first, "*(") {
            end += delimited_len(tail.clone().skip(start), "*(", ')', false)?;
        } else if word_is(first, "*") || word_is(first, "!") {
            end += 1;
            let span = after_comments(tail.clone(), end);
            if word_is(first, "*")
                && tail
                    .clone()
                    .nth(span)
                    .is_some_and(|element| starts_with(element, "("))
            {
                end = span + delimited_len(tail.clone().skip(span), "(", ')', false)?;
            }
        }
        let label = after_comments(tail.clone(), end);
        if tail
            .clone()
            .nth(label)
            .is_some_and(|element| starts_with(element, "["))
        {
            end = label + delimited_len(tail.clone().skip(label), "[", ']', false)?;
        }
    }

    let consumed = if end > start { end } else { 0 };
    let mut marker = head;
    let hang = marker.chars().count() + 1;
    if consumed > 0 {
        let prefix_start = if tail.clone().take(start).any(is_comment) {
            0
        } else {
            start
        };
        for element in tail.skip(prefix_start).take(consumed - prefix_start) {
            marker.push_str(&element.to_string());
        }
    }
    let following_consumed = consumed.saturating_sub(attached.len());
    let content = attached.into_iter().skip(consumed).collect();
    Some((
        ListItem {
            doc_lines,
            marker,
            hang,
            glue_body: false,
            chunks: vec![content],
            blank_before: false,
        },
        following_consumed,
    ))
}

fn is_comment(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::COMMENT
}

fn is_gap(element: &SyntaxElement) -> bool {
    is_comment(element) || is_collapsible_trivia(element.kind())
}

fn word_is(element: &SyntaxElement, text: &str) -> bool {
    element
        .as_token()
        .is_some_and(|token| token.kind() == SyntaxKind::WORD && token.text() == text)
}

fn starts_with(element: &SyntaxElement, prefix: &str) -> bool {
    match element {
        SyntaxElement::Token(token) => token.text().starts_with(prefix),
        SyntaxElement::Node(node) => node.kind() == SyntaxKind::OPTIONAL && prefix == "[",
    }
}

/// A glued comment suppresses its end of line and any indentation on the
/// next line. A space before the first comment has already ended the peek.
fn after_comments<'a>(elements: impl Iterator<Item = &'a SyntaxElement>, start: usize) -> usize {
    let mut following = elements.skip(start).peekable();
    if following.peek().is_some_and(|element| is_comment(element)) {
        start + following.take_while(|element| is_gap(element)).count()
    } else {
        start
    }
}

/// Find a delimiter at a CST element boundary. Braces hide delimiters from
/// TeX's argument scanner, and control symbols such as \) are atomic. The
/// environment's xparse argument also balances nested parentheses. Item spans
/// and labels are primitive delimited arguments and stop at the first exposed
/// closer. An incomplete or unsplittable shape leaves the environment intact.
fn delimited_len<'a>(
    elements: impl Iterator<Item = &'a SyntaxElement>,
    prefix: &str,
    close: char,
    nested: bool,
) -> Option<usize> {
    let opener = prefix.chars().last()?;
    let mut first = true;
    let mut braces = 0usize;
    let mut depth = 1usize;
    for (index, element) in elements.enumerate() {
        let tokens = element
            .as_node()
            .into_iter()
            .flat_map(|node| {
                node.descendants_with_tokens()
                    .filter_map(SyntaxElement::into_token)
            })
            .chain(element.as_token().cloned());
        for token in tokens {
            let text = token.text();
            if token.kind() == SyntaxKind::VERB
                || (braces == 0 && token.kind() == SyntaxKind::CONTROL_WORD && text == "\\task")
            {
                return None;
            }
            let text = if first {
                first = false;
                text.strip_prefix(prefix)?
            } else {
                match token.kind() {
                    SyntaxKind::L_BRACE => {
                        braces += 1;
                        continue;
                    }
                    SyntaxKind::R_BRACE => {
                        braces = braces.checked_sub(1)?;
                        continue;
                    }
                    SyntaxKind::WORD | SyntaxKind::L_BRACKET | SyntaxKind::R_BRACKET
                        if braces == 0 => {}
                    _ => continue,
                }
                text
            };
            for (offset, ch) in text.char_indices() {
                if nested && ch == opener {
                    depth += 1;
                } else if ch == close {
                    depth -= 1;
                    if depth == 0 {
                        return (offset + ch.len_utf8() == text.len()
                            && token.text_range().end() == element.text_range().end())
                        .then_some(index + 1);
                    }
                }
            }
        }
    }
    None
}
