//! Layout for the built-in algpseudocode and legacy algorithmic rows.

use std::collections::HashSet;

use super::{
    AstNode, EnvParts, Environment, Ir, LowerCtx, ReflowKind, SyntaxElement, SyntaxKind,
    SyntaxNode, ambiguous_display_dollars, attached_arg_kind, command_name, flatten_inline_prose,
    frame_environment, is_collapsible_trivia, is_lifted_comment, is_trivia, lower_prose_stream,
    ranges_overlap, reflow_elements, split_environment, trailing_control_newline,
    trim_leading_break, trim_trailing_break,
};
use crate::ast::group_command_name;
use crate::semantic::ArgKind;

#[derive(Clone, Copy)]
enum Role {
    Open(&'static str),
    Branch { closer: &'static str, last: bool },
    Close,
    Statement,
}

/// The role and its positional header shape. The legacy package accepts an
/// optional comment before the condition (or alone on a parameterless header).
fn marker(name: &str) -> Option<(Role, usize, bool)> {
    use Role::{Branch, Close, Open, Statement};

    Some(match name {
        "Procedure" => (Open("EndProcedure"), 2, false),
        "Function" => (Open("EndFunction"), 2, false),
        "For" | "ForAll" => (Open("EndFor"), 1, false),
        "While" => (Open("EndWhile"), 1, false),
        "Loop" => (Open("EndLoop"), 0, false),
        "Repeat" => (Open("Until"), 0, false),
        "If" => (Open("EndIf"), 1, false),
        "FOR" | "FORALL" => (Open("ENDFOR"), 1, true),
        "WHILE" => (Open("ENDWHILE"), 1, true),
        "LOOP" => (Open("ENDLOOP"), 0, true),
        "REPEAT" => (Open("UNTIL"), 0, true),
        "IF" => (Open("ENDIF"), 1, true),
        "INPUTS" => (Open("ENDINPUTS"), 0, true),
        "OUTPUTS" => (Open("ENDOUTPUTS"), 0, true),
        "BODY" => (Open("ENDBODY"), 0, true),
        "ElsIf" => (
            Branch {
                closer: "EndIf",
                last: false,
            },
            1,
            false,
        ),
        "Else" => (
            Branch {
                closer: "EndIf",
                last: true,
            },
            0,
            false,
        ),
        "ELSIF" => (
            Branch {
                closer: "ENDIF",
                last: false,
            },
            1,
            true,
        ),
        "ELSE" => (
            Branch {
                closer: "ENDIF",
                last: true,
            },
            0,
            true,
        ),
        "Until" | "UNTIL" => (Close, 1, false),
        "EndProcedure" | "EndFunction" | "EndFor" | "EndWhile" | "EndLoop" | "EndIf" | "ENDFOR"
        | "ENDWHILE" | "ENDLOOP" | "ENDIF" | "ENDINPUTS" | "ENDOUTPUTS" | "ENDBODY" => {
            (Close, 0, false)
        }
        // The legacy \GLOBALS prints a keyword inline without starting a list item.
        "State" | "Statex" | "Require" | "Ensure" | "STATE" | "STATEx" | "STMT" | "REQUIRE"
        | "ENSURE" | "PRINT" | "RETURN" => (Statement, 0, false),
        _ => return None,
    })
}

fn header_matches(command: &SyntaxNode, required: usize, optional: bool) -> bool {
    let mut args = command
        .children_with_tokens()
        .filter(|el| {
            !matches!(
                el.kind(),
                SyntaxKind::CONTROL_WORD | SyntaxKind::DOC_COMMENT
            ) && !is_trivia(el.kind())
        })
        .peekable();
    if optional && args.peek().and_then(attached_arg_kind) == Some(ArgKind::Bracket) {
        args.next();
    }
    (0..required).all(|_| args.next().as_ref().and_then(attached_arg_kind) == Some(ArgKind::Brace))
        && args.next().is_none()
}

fn flatten(element: SyntaxElement, body: &mut Vec<SyntaxElement>) {
    match element {
        SyntaxElement::Node(node)
            if matches!(node.kind(), SyntaxKind::PARAGRAPH | SyntaxKind::STATEMENT) =>
        {
            for child in node.children_with_tokens() {
                flatten(child, body);
            }
        }
        other => body.push(other),
    }
}

/// These definitions target the selected algorithmicx language. They can
/// withdraw the layout proof without supplying a document-wide signature.
fn language_overrides(root: SyntaxNode) -> HashSet<String> {
    root.descendants()
        .filter(|node| node.kind() == SyntaxKind::COMMAND)
        .filter(|node| {
            matches!(
                command_name(node).as_deref(),
                Some("algnewcommand" | "algrenewcommand")
            )
        })
        .filter_map(|node| {
            if let Some(group) = node
                .children()
                .find(|child| child.kind() == SyntaxKind::GROUP)
            {
                return group_command_name(&group);
            }
            let next = std::iter::successors(
                node.next_sibling_or_token(),
                SyntaxElement::next_sibling_or_token,
            )
            .find(|el| !is_trivia(el.kind()))?;
            command_name(
                next.as_node()
                    .filter(|node| node.kind() == SyntaxKind::COMMAND)?,
            )
        })
        .filter(|name| marker(name).is_some())
        .map(|name| name.to_string())
        .collect()
}

pub(super) fn lower(node: &SyntaxNode, cx: LowerCtx<'_>) -> Option<Ir> {
    let range = node.text_range();
    if cx.overlaps_expl3(range)
        || cx
            .suppressed
            .iter()
            .any(|&span| ranges_overlap(span, range))
    {
        return None;
    }
    Environment::cast(node.clone())?.end()?;
    let EnvParts {
        leading,
        begin,
        body,
        end,
        lifted,
        ..
    } = split_environment(node, cx);
    let mut elements = Vec::new();
    for element in body {
        if element.as_node().is_some_and(|child| {
            child.kind() == SyntaxKind::PARAGRAPH
                && ambiguous_display_dollars(child, |at| cx.in_expl3_region(at)).is_some()
        }) {
            return None;
        }
        flatten(element, &mut elements);
    }
    elements.retain(|el| !is_lifted_comment(el, lifted.as_ref()));
    let first = elements
        .iter()
        .position(|el| !is_collapsible_trivia(el.kind()))?;
    let (leading_gap, elements) = elements.split_at(first);

    // Validate the entire sequence before laying out any row. Each entry holds
    // the closer spelling (which also distinguishes the dialect) and whether a
    // final else branch has already occurred.
    let mut blocks = Vec::new();
    let mut rows = Vec::new();
    let overrides = cx
        .algorithmic_overrides
        .get_or_init(|| language_overrides(node.ancestors().last().unwrap()));
    let mut quoted = false;
    for (index, el) in elements.iter().enumerate() {
        if is_trivia(el.kind()) {
            continue;
        }
        if std::mem::take(&mut quoted) {
            continue;
        }
        let Some(command) = el.as_node().filter(|n| n.kind() == SyntaxKind::COMMAND) else {
            continue;
        };
        let Some(name) = command_name(command) else {
            continue;
        };
        if name == "string" {
            quoted = !command
                .children_with_tokens()
                .any(|el| attached_arg_kind(&el).is_some());
            continue;
        }
        let Some((role, required, optional)) = marker(&name) else {
            continue;
        };
        if overrides.contains(name.as_str())
            || cx.signatures.overrides_command(command)
            || !matches!(role, Role::Statement) && !header_matches(command, required, optional)
        {
            return None;
        }
        let mut depth = blocks.len();
        match role {
            Role::Open(closer) => blocks.push((closer, false)),
            Role::Branch { closer, last } => {
                let (expected, final_branch) = blocks.last_mut()?;
                if *expected != closer || *final_branch {
                    return None;
                }
                *final_branch = last;
                depth -= 1;
            }
            Role::Close => {
                if blocks.pop()?.0 != name.as_str() {
                    return None;
                }
                depth -= 1;
            }
            Role::Statement => {}
        }
        rows.push((index, depth));
    }
    if rows.is_empty() || !blocks.is_empty() {
        return None;
    }

    let mut parts = Vec::new();
    let mut blank = has_blank_line(leading_gap, false);
    let mut start = 0;
    let mut depth = 0;
    for (next, next_depth) in rows.into_iter().chain([(elements.len(), 0)]) {
        if start < next {
            let (row, following_blank) = lower_row(&elements[start..next], cx);
            let separator = if blank {
                Ir::empty_line()
            } else if parts.is_empty() {
                Ir::Nil
            } else {
                Ir::hard_line()
            };
            // The separator belongs to the new row so that the printer starts
            // it at the same depth as its continuation lines. Built-in row
            // starts open a list item or close a list, consuming any space
            // added at a glued boundary.
            parts.push(Ir::align(
                cx.indent_width * depth,
                Ir::concat([separator, row]),
            ));
            blank = following_blank;
        }
        start = next;
        depth = next_depth;
    }
    if blank {
        parts.push(Ir::empty_line());
    }
    Some(frame_environment(
        node,
        leading,
        begin,
        Ir::concat(parts),
        end,
        cx,
    ))
}

fn lower_row(elements: &[SyntaxElement], cx: LowerCtx<'_>) -> (Ir, bool) {
    let end = elements
        .iter()
        .rposition(|el| !is_collapsible_trivia(el.kind()))
        .map_or(0, |index| index + 1);
    let (row, gap) = elements.split_at(end);
    let blank = has_blank_line(gap, trailing_control_newline(row).is_some());
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < row.len() {
        if !is_collapsible_trivia(row[index].kind()) {
            index += 1;
            continue;
        }
        let gap_start = index;
        while row
            .get(index)
            .is_some_and(|el| is_collapsible_trivia(el.kind()))
        {
            index += 1;
        }
        let chunk = &row[start..gap_start];
        if has_blank_line(
            &row[gap_start..index],
            trailing_control_newline(chunk).is_some(),
        ) {
            chunks.push(lower_row_chunk(chunk, cx));
            start = index;
        }
    }
    chunks.push(lower_row_chunk(&row[start..], cx));
    (Ir::join(Ir::empty_line(), chunks), blank)
}

fn lower_row_chunk(row: &[SyntaxElement], cx: LowerCtx<'_>) -> Ir {
    let cx = cx.absorbing_trailing_control_newline(row);
    let ir = if cx.wraps_prose() {
        reflow_elements(row.iter().cloned(), cx, ReflowKind::ProseArg)
    } else {
        let flat = flatten_inline_prose(row.to_vec(), cx, false);
        Ir::concat(lower_prose_stream(flat.into_iter(), cx))
    };
    trim_leading_break(trim_trailing_break(ir))
}

fn has_blank_line(gap: &[SyntaxElement], follows_control_newline: bool) -> bool {
    gap.iter()
        .filter(|el| el.kind() == SyntaxKind::NEWLINE)
        .nth(usize::from(!follows_control_newline))
        .is_some()
}
