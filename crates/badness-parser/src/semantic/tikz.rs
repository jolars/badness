//! The TikZ/pgf statement *unit model*: which gaps inside a picture-body
//! `STATEMENT` are unit-internal and must never become width-break
//! opportunities.
//!
//! The parser's `STATEMENT` node owns a statement's *extent* (everything up to
//! the top-level `;`), which is all the boundary layout and the continuation
//! hang need. What extent cannot give is good breaks *inside* a statement: the
//! interior is an undifferentiated atom stream, so a width fill would happily
//! break a coordinate from its operation (`\draw (6,6)` / `circle (3);`) or an
//! `at` from its coordinate. These are vocabulary-dependent relationships, so
//! they belong in the semantic layer rather than the grammar. A missed or
//! incorrect relationship can affect line breaking, but never the syntax tree.
//!
//! The glue map gives each authored
//! gap between a statement's top-level elements, one verdict -- unit-internal
//! (render as a single space, never break) or neutral (an ordinary break
//! opportunity). Everything unrecognized is neutral. All
//! reads are non-trivia token text, so the verdicts are Tier 1 by
//! construction: no trivia predicate is consulted, and a width wrap re-derives
//! the same units on every pass.

use crate::ast::{AstNode, Command, command_name};
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, is_collapsible_trivia};
use rowan::Direction;

/// Find the leading `\pic` command that takes this group as its pic type.
///
/// The generic parser attaches the group to the command when only optionals
/// precede it. A name or position instead leaves the group in the statement
/// stream. In both shapes, only the first brace group outside the header's
/// delimiters is the argument that TikZ sends to PGF's key processor.
pub fn pic_argument_head(group: &SyntaxNode) -> Option<SyntaxNode> {
    if !closed_group(group) {
        return None;
    }
    let parent = group.parent()?;
    let (head, statement) = match parent.kind() {
        SyntaxKind::COMMAND => (parent.clone(), parent.parent()?),
        SyntaxKind::STATEMENT => (parent.first_child()?, parent),
        _ => return None,
    };
    if statement.kind() != SyntaxKind::STATEMENT
        || statement.first_child().as_ref() != Some(&head)
        || head.kind() != SyntaxKind::COMMAND
        || command_name(&head).as_deref() != Some("pic")
    {
        return None;
    }

    let attached = head
        .children_with_tokens()
        .skip_while(|element| element.kind() != SyntaxKind::CONTROL_WORD)
        .skip(1);
    let siblings = head.siblings_with_tokens(Direction::Next).skip(1);
    let mut parens = 0;
    let mut brackets = 0;
    let mut expects_position = false;
    for element in attached.chain(siblings) {
        if element.as_node() == Some(group) {
            return (parens == 0 && brackets == 0 && !expects_position).then_some(head);
        }
        match element.kind() {
            SyntaxKind::L_BRACKET if !expects_position => brackets += 1,
            SyntaxKind::R_BRACKET if brackets > 0 => brackets -= 1,
            _ if brackets > 0 => {}
            SyntaxKind::WORD => {
                let word = element.as_token()?.text();
                if parens == 0 {
                    if word == "at" && !expects_position {
                        expects_position = true;
                        continue;
                    }
                    if !word.starts_with('(') {
                        return None;
                    }
                    expects_position = false;
                }
                // Parentheses can share a WORD with coordinate content.
                // Ignore delimiters inside option lists and child nodes.
                for byte in word.bytes() {
                    match byte {
                        b'(' => parens += 1,
                        b')' if parens > 0 => parens -= 1,
                        _ if parens == 0 => return None,
                        _ => {}
                    }
                }
            }
            _ if parens > 0 => {}
            SyntaxKind::OPTIONAL
                if !expects_position
                    && element.as_node()?.last_token()?.kind() == SyntaxKind::R_BRACKET => {}
            SyntaxKind::COMMENT => {}
            kind if is_collapsible_trivia(kind) => {}
            _ => return None,
        }
    }
    None
}

/// Return the last element of a complete, semicolon-free construct at the
/// head of a picture statement. The CST still groups through the next `;`.
/// Recognize PGF setters and literal loops with slash-separated variables
/// and a braced list and body. An unbraced loop owns the following
/// semicolon-terminated command and must stay together.
pub fn standalone_prefix_end(elements: &[SyntaxElement]) -> Option<usize> {
    let mut parts = elements
        .iter()
        .enumerate()
        .filter(|(_, element)| !is_collapsible_trivia(element.kind()));
    let (start, head) = parts.next()?;
    let head = Command::cast(head.as_node()?.clone())?;
    let name = head.name()?;
    match name.as_str() {
        "pgfmathsetmacro" | "tikzset" => {
            let mut args = head
                .syntax()
                .children()
                .filter(|child| child.kind() != SyntaxKind::DOC_COMMENT);
            let arity = if name == "tikzset" { 1 } else { 2 };
            for _ in 0..arity {
                if !closed_group(&args.next()?) {
                    return None;
                }
            }
            args.next().is_none().then_some(start)
        }
        "foreach" => braced_foreach(elements).map(|groups| groups.body),
        _ => None,
    }
}

/// Positions of `in` and the two braced groups in a literal loop header.
pub struct BracedForeach {
    pub keyword: usize,
    pub list: usize,
    pub body: usize,
}

/// Recognize a literal `\foreach` with slash-separated variables, a braced
/// list, and a braced body. Leave options, unbraced forms, and nonliteral
/// operands to the caller's fallback.
pub fn braced_foreach(elements: &[SyntaxElement]) -> Option<BracedForeach> {
    let mut parts = elements
        .iter()
        .enumerate()
        .filter(|(_, element)| !is_collapsible_trivia(element.kind()));
    let head = parts.next()?.1.as_node()?;
    if !bare_control_word(head) || command_name(head).as_deref() != Some("foreach") {
        return None;
    }
    let keyword = loop {
        if !bare_control_word(parts.next()?.1.as_node()?) {
            return None;
        }
        let (index, element) = parts.next()?;
        let token = element.as_token()?;
        match (token.kind(), token.text()) {
            (SyntaxKind::WORD, "/") => {}
            (SyntaxKind::WORD, "in") => break index,
            _ => return None,
        }
    };
    let (list, list_group) = parts.next()?;
    let (body, body_group) = parts.next()?;
    (closed_group(list_group.as_node()?) && closed_group(body_group.as_node()?)).then_some(
        BracedForeach {
            keyword,
            list,
            body,
        },
    )
}

fn bare_control_word(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::COMMAND
        && node
            .last_child_or_token()
            .is_some_and(|element| element.kind() == SyntaxKind::CONTROL_WORD)
}

fn closed_group(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::GROUP
        && node
            .last_child_or_token()
            .is_some_and(|element| element.kind() == SyntaxKind::R_BRACE)
}

/// Path operators: a break lands *before* one (the idiomatic continuation
/// lead), and the operator binds **forward** to whatever it connects.
fn is_path_operator(text: &str) -> bool {
    matches!(text, "--" | "|-" | "-|" | "..")
}

/// Path operation and connective keywords that bind **forward** to their
/// argument (`circle (1)`, `node {A}`, `to [out=90]`, `controls (a)`), and
/// which a preceding coordinate binds **to** (`(6,6) circle` never splits).
///
/// Curated, and deliberately small: these are pgf's core path vocabulary, the
/// words whose split from their neighbors reads as broken TikZ. A library verb
/// not listed here degrades to a neutral gap -- today's layout -- which is the
/// admission bargain of keeping the model semantic-side.
fn is_operation_keyword(text: &str) -> bool {
    matches!(
        text,
        "circle"
            | "rectangle"
            | "ellipse"
            | "arc"
            | "grid"
            | "parabola"
            | "sin"
            | "cos"
            | "plot"
            | "coordinate"
            | "node"
            | "pic"
            | "edge"
            | "to"
            | "controls"
            | "and"
    )
}

/// A coordinate-shaped word: `(0,0)`, `(a.north)`, `(3);` (the terminator rides
/// the word), the relative forms `+(1,0)` / `++(1,0)`, or a coordinate's
/// closing tail -- a word ending in `)`, which is how a multi-token coordinate
/// (`(\point)`, where `\point` lexes as its own `CONTROL_WORD`) presents its
/// last element. A cheap shape test, not a coordinate parser -- it exists only
/// to decide whether a following operation keyword belongs to this word, so
/// only the *preceding* side of a gap ever consults it.
fn is_coordinate_shaped(text: &str) -> bool {
    let bare = text
        .strip_prefix("++")
        .or_else(|| text.strip_prefix('+'))
        .unwrap_or(text);
    bare.starts_with('(') || bare.ends_with(')')
}

/// What the glue rules need to know about one non-trivia element.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitPart {
    /// `--`, `|-`, `-|`, `..` -- binds forward.
    Operator,
    /// `at` -- binds both sides (`\node (D) at (0,0)` never splits around it).
    At,
    /// A curated operation/connective keyword -- binds forward, and a
    /// coordinate before it binds to it.
    Operation,
    /// A coordinate-shaped `WORD`.
    Coordinate,
    /// A `%` comment: never glued on either side -- a comment must end its
    /// line, so a glue verdict across one would be a promise the layout
    /// cannot keep.
    Comment,
    /// Everything else: commands, groups, brackets, ordinary words.
    Other,
}

fn classify(element: &SyntaxElement) -> UnitPart {
    match element {
        SyntaxElement::Token(token) => match token.kind() {
            SyntaxKind::COMMENT => UnitPart::Comment,
            SyntaxKind::WORD => {
                let text = token.text();
                if is_path_operator(text) {
                    UnitPart::Operator
                } else if text == "at" {
                    UnitPart::At
                } else if is_operation_keyword(text) {
                    UnitPart::Operation
                } else if is_coordinate_shaped(text) {
                    UnitPart::Coordinate
                } else {
                    UnitPart::Other
                }
            }
            _ => UnitPart::Other,
        },
        SyntaxElement::Node(_) => UnitPart::Other,
    }
}

/// Mark boundaries inside balanced parenthesized spans in a path. Parentheses
/// can share a WORD with other path syntax, as in `--++(a` or `center);`.
/// Child nodes, loose option lists, and flattened brace arguments have their
/// own contents, so their parentheses cannot open or close a coordinate in
/// the surrounding stream.
fn coordinate_interiors(elements: &[SyntaxElement]) -> Vec<bool> {
    let mut interiors = vec![false; elements.len()];
    let mut start = 0;
    let mut depth = 0;
    let mut brace_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut at_coordinate_start = false;
    for (idx, element) in elements.iter().enumerate() {
        match element.kind() {
            SyntaxKind::L_BRACE => {
                brace_depth += 1;
                at_coordinate_start = false;
            }
            SyntaxKind::R_BRACE => brace_depth = brace_depth.saturating_sub(1),
            // Inside a coordinate, only a leading bracket opens options.
            // A bracket later in the coordinate can be part of a node name.
            SyntaxKind::L_BRACKET
                if brace_depth == 0 && (depth == 0 || bracket_depth > 0 || at_coordinate_start) =>
            {
                bracket_depth += 1;
                at_coordinate_start = false;
            }
            SyntaxKind::R_BRACKET if brace_depth == 0 => {
                bracket_depth = bracket_depth.saturating_sub(1);
                at_coordinate_start = false;
            }
            SyntaxKind::WORD if brace_depth == 0 && bracket_depth == 0 => {
                for byte in element.as_token().unwrap().text().bytes() {
                    at_coordinate_start = depth == 0 && byte == b'(';
                    match byte {
                        b'(' => {
                            if depth == 0 {
                                start = idx;
                            }
                            depth += 1;
                        }
                        b')' if depth > 0 => {
                            depth -= 1;
                            if depth == 0 {
                                interiors[start + 1..idx + 1].fill(true);
                            }
                        }
                        _ => {}
                    }
                }
            }
            SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE | SyntaxKind::COMMENT => {}
            _ => at_coordinate_start = false,
        }
    }
    interiors
}

/// Per-element glue verdicts for a `STATEMENT`'s top-level element stream.
///
/// `glue_before[i]` is `true` when the authored gap immediately before
/// `elements[i]` is unit-internal: the formatter renders it as a single space
/// and never breaks there. Entries for trivia elements, and for elements with
/// no gap before them (glued in the source -- adjacency already forms one
/// atom), are `false` and meaningless.
///
/// The rules, each backed by the corpus survey:
///
/// - a path **operator binds forward** (`-- (1,1)` is one unit; the break
///   point is *before* the operator);
/// - **`at` binds both sides** (`at` is essentially never split from its
///   coordinate in the wild);
/// - an **operation keyword binds forward** to its argument
///   (`circle (1)`, `node {A}`, `controls (a)`);
/// - a **coordinate binds to a following operation keyword**
///   (`(6,6) circle (3)` -- the split the model exists to forbid);
/// - inside a **balanced coordinate**, gaps stay unbroken (`(n center)`);
/// - inside a **loose bracket run** (a statement-level `[`...`]`, an options
///   list) a gap glues unless it follows a comma: `edge [loop above]` never
///   splits an option mid-phrase, while a long keyval run still breaks at its
///   entry boundaries -- the comma convention every keyval layout here uses.
///
/// A comment on either side of a gap suppresses every rule, including a
/// documentation comment bound to the next element.
pub fn statement_glue(elements: &[SyntaxElement]) -> Vec<bool> {
    let mut glue = coordinate_interiors(elements);
    let mut prev: Option<UnitPart> = None;
    let mut prev_ends_comma = false;
    let mut saw_gap = false;
    let mut bracket_depth = 0usize;
    for (idx, element) in elements.iter().enumerate() {
        let inside_coordinate = std::mem::take(&mut glue[idx]);
        if matches!(element.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE) {
            saw_gap = true;
            continue;
        }
        let part = classify(element);
        if let Some(prev) = prev
            && saw_gap
            && prev != UnitPart::Comment
            && part != UnitPart::Comment
            && !element.as_node().is_some_and(|node| {
                node.kind() == SyntaxKind::DOC_COMMENT
                    || node
                        .first_child()
                        .is_some_and(|child| child.kind() == SyntaxKind::DOC_COMMENT)
            })
        {
            glue[idx] = inside_coordinate
                || (bracket_depth > 0 && !prev_ends_comma)
                || matches!(
                    prev,
                    UnitPart::Operator | UnitPart::At | UnitPart::Operation
                )
                || part == UnitPart::At
                || (prev == UnitPart::Coordinate && part == UnitPart::Operation);
        }
        match element.kind() {
            SyntaxKind::L_BRACKET if !inside_coordinate => bracket_depth += 1,
            SyntaxKind::R_BRACKET if !inside_coordinate => {
                bracket_depth = bracket_depth.saturating_sub(1);
            }
            _ => {}
        }
        prev_ends_comma = element
            .as_token()
            .is_some_and(|token| token.text().ends_with(','));
        prev = Some(part);
        saw_gap = false;
    }
    glue
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;
    use crate::syntax::SyntaxNode;

    #[test]
    fn pic_argument_is_the_first_group_outside_the_header() {
        let input = r"\begin{tikzpicture}
\pic at ([xshift={1cm}]my node.center) {my pic};
\pic {another pic} {extra group};
\pic at {missing coordinate};
\node {node text};
\end{tikzpicture}";
        let args: Vec<_> = parse(input)
            .syntax()
            .descendants()
            .filter(|node| pic_argument_head(node).is_some())
            .map(|node| node.text().to_string())
            .collect();
        assert_eq!(args, ["{my pic}", "{another pic}"]);
    }

    fn units(picture_body: &str) -> String {
        let input = format!("\\begin{{tikzpicture}}\n{picture_body}\n\\end{{tikzpicture}}\n");
        let parsed = parse(&input);
        assert_eq!(parsed.syntax().to_string(), input, "losslessness");
        let stmt: SyntaxNode = parsed
            .syntax()
            .descendants()
            .find(|n| n.kind() == SyntaxKind::STATEMENT)
            .expect("a STATEMENT node");
        let elements: Vec<SyntaxElement> = stmt.children_with_tokens().collect();
        let glue = statement_glue(&elements);
        let mut out = String::new();
        let mut pending_gap = false;
        for (idx, element) in elements.iter().enumerate() {
            if matches!(element.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE) {
                pending_gap = true;
                continue;
            }
            if pending_gap {
                out.push(if glue[idx] { '·' } else { '|' });
                pending_gap = false;
            }
            out.push_str(&element.to_string().replace('\n', "␤"));
        }
        out
    }

    #[test]
    fn an_operator_binds_forward_and_a_break_lands_before_it() {
        assert_eq!(
            units(r"\draw (0,0) -- (1,1) -- cycle;"),
            r"\draw|(0,0)|--·(1,1)|--·cycle;"
        );
    }

    #[test]
    fn a_coordinate_binds_its_operation_and_the_operation_its_argument() {
        assert_eq!(
            units(r"\draw (6,6) circle (3);"),
            r"\draw|(6,6)·circle·(3);"
        );
    }

    #[test]
    fn at_binds_both_sides() {
        assert_eq!(
            units(r"\node (D) at (0,0) {A};"),
            r"\node|(D)·at·(0,0)|{A};"
        );
    }

    #[test]
    fn a_mid_path_node_and_its_label_are_one_unit() {
        assert_eq!(
            units(r"\draw (0,0) -- (2,2) node {above};"),
            r"\draw|(0,0)|--·(2,2)·node·{above};"
        );
    }

    #[test]
    fn a_controls_clause_chains_and_the_break_stays_before_the_operator() {
        assert_eq!(
            units(r"\draw (0,0) .. controls (1,1) and (2,0) .. (3,0);"),
            r"\draw|(0,0)|..·controls·(1,1)·and·(2,0)|..·(3,0);"
        );
    }

    #[test]
    fn relative_coordinates_are_coordinate_shaped() {
        assert_eq!(
            units(r"\draw (0,0) -- ++(1,0) circle (2pt);"),
            r"\draw|(0,0)|--·++(1,0)·circle·(2pt);"
        );
    }

    #[test]
    fn a_comment_suppresses_glue_on_both_sides() {
        assert_eq!(
            units("\\draw (0,0) -- % note\n(1,1);"),
            r"\draw|(0,0)|--|% note|(1,1);"
        );
    }

    #[test]
    fn unrecognized_vocabulary_stays_neutral() {
        assert_eq!(
            units(r"\legend{a} extra words here;"),
            r"\legend{a}|extra|words|here;"
        );
    }

    #[test]
    fn an_options_bracket_run_is_one_unit() {
        assert_eq!(
            units(r"\path (A) edge [loop above, red] node {x} (B);"),
            r"\path|(A)·edge·[loop·above,|red]|node·{x}|(B);"
        );
    }

    #[test]
    fn a_multi_token_coordinate_tail_still_binds_its_operation() {
        assert_eq!(
            units(r"\fill (\point) circle [radius=2pt];"),
            r"\fill|(\point)·circle·[radius=2pt];"
        );
    }

    #[test]
    fn coordinate_interiors_glue_without_joining_adjacent_coordinates() {
        assert_eq!(
            units(r"\draw (first node)--++(second node) (third node);"),
            r"\draw|(first·node)--++(second·node)|(third·node);"
        );
    }

    #[test]
    fn nested_and_opaque_parentheses_do_not_end_the_coordinate_early() {
        assert_eq!(
            units(r"\draw ({)}, max(3, 4) + 1);"),
            r"\draw|({)},·max(3,·4)·+·1);"
        );
    }

    #[test]
    fn loose_options_do_not_open_coordinates() {
        assert_eq!(
            units(r"\path (A) edge [label=(, red] (second node) (B);"),
            r"\path|(A)·edge·[label=(,|red]|(second·node)|(B);"
        );
    }

    #[test]
    fn node_name_brackets_do_not_change_option_boundaries() {
        assert_eq!(
            units(r"\draw (a [b) edge [thick, blue, densely dashed] (c] d);"),
            r"\draw|(a·[b)·edge·[thick,|blue,|densely·dashed]|(c]·d);"
        );
    }

    #[test]
    fn leading_coordinate_options_can_contain_parentheses() {
        assert_eq!(
            units(r"\draw ([label=(] n center);"),
            r"\draw|([label=(]·n·center);"
        );
    }

    #[test]
    fn an_unclosed_coordinate_does_not_glue_the_rest_of_the_statement() {
        assert_eq!(
            units(r"\draw (missing close words;"),
            r"\draw|(missing|close|words;"
        );
    }

    #[test]
    fn a_comment_inside_a_coordinate_keeps_its_line_boundary() {
        assert_eq!(
            units("\\draw (first % note with )\nsecond third);"),
            r"\draw|(first|% note with )|second·third);"
        );
    }

    #[test]
    fn a_source_glued_pair_needs_no_verdict() {
        assert_eq!(units(r"\draw (0,0)--(1,1);"), r"\draw|(0,0)--(1,1);");
    }
}
