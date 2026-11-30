//! `ellipsis`: a literal run of three (or more) periods where a real ellipsis
//! command belongs (`\dots` in text, `\ldots`/`\cdots` in math). Mirrors ChkTeX
//! rule 11 and `lacheck`.
//!
//! Typing `...` sets three tight full stops with ordinary inter-letter spacing;
//! LaTeX's ellipsis commands set correctly spaced dots. The right command
//! depends on mode:
//!
//! - **Text.** `\dots` is the kernel's text ellipsis and is unambiguous, so the
//!   fix is `Safe`: it swaps just the dot run for `\dots`. A trailing space is
//!   appended only when the run is immediately followed by an ASCII letter
//!   (`foo...bar` -> `foo\dots bar`), so the control word cannot glue onto the
//!   following word; TeX absorbs that space, so meaning is preserved. Correct by
//!   construction (tenet 1): the result parses and stays lossless.
//! - **Math.** `\ldots` (baseline, for lists like `a_1, \ldots, a_n`) and
//!   `\cdots` (centered, for `a_1 + \cdots + a_n`) are *not* interchangeable; the
//!   right one depends on the neighboring atoms. We guess from the adjacent
//!   semantic atoms — a binary/relation neighbor picks `\cdots`, otherwise
//!   `\ldots` — and mark the fix `Unsafe`, since the guess can be wrong
//!   and the choice changes the typeset output. `--fix` leaves it alone;
//!   `--unsafe-fixes` and the editor code action apply it.
//!
//! The rule reads only `WORD` tokens, so comments, `\verb`, and verbatim
//! environments never lex as `WORD`. The shared mode index classifies each dot
//! run as text, math, or unknown. Shared gates in `super` skip two argument
//! contexts: a doc/ltxdoc description command
//! (`\DescribeMacro{\foo[...]}` — a syntax placeholder) and a pgffor `\foreach`
//! range (`\foreach \x in {0,20,...,350}`). The rule also skips the range
//! operator in pgfplots' `samples at` list.

use std::path::PathBuf;

use rowan::Direction::{Next, Prev};

use crate::ast::command_name;
use crate::linter::diagnostic::{Diagnostic, Fix, Severity};
use crate::semantic::{MathAtomInfo, MathClass, math_atoms, math_char_info};
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, is_trivia};

use super::{Example, Rule, RuleContext};

const EXAMPLES: &[Example] = &[
    Example {
        caption: "Literal dots in text:",
        source: "See Chapter 2, 3, ... for details.\n",
    },
    Example {
        caption: "Literal dots in a math sum (an operator neighbor picks `\\cdots`):",
        source: "$a_1 + ... + a_n$\n",
    },
];

pub struct Ellipsis;

impl Rule for Ellipsis {
    fn id(&self) -> &'static str {
        "ellipsis"
    }

    fn emits_fix(&self) -> bool {
        true
    }

    fn default_severity(&self) -> Severity {
        Severity::Warning
    }

    fn description(&self) -> &'static str {
        "Flag a literal run of three or more periods (`...`) where an ellipsis command \
         belongs. Literal periods set tight full stops, while LaTeX's ellipsis commands \
         set correctly spaced dots. In text, the fix is a **safe** replacement with \
         `\\dots`. It adds a space before a following letter so the control word cannot \
         merge with the next word.\n\nIn math, `\\ldots` (baseline dots for comma \
         lists) and `\\cdots` (centered dots for operator chains) are not \
         interchangeable. The fix is therefore **unsafe**: it chooses `\\cdots` beside \
         an operator or relation and `\\ldots` otherwise. It applies only with \
         `--unsafe-fixes` or an editor code action. The rule never touches comments or \
         verbatim content."
    }

    fn examples(&self) -> &'static [Example] {
        EXAMPLES
    }

    fn interests(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::WORD]
    }

    fn check(&self, el: &SyntaxElement, ctx: &RuleContext<'_>, sink: &mut Vec<Diagnostic>) {
        let Some(tok) = el.as_token() else {
            return;
        };
        let text = tok.text();
        // Cheap reject: most words hold no dot run at all.
        if !text.contains("...") {
            return;
        }
        // `\DescribeMacro{\foo[...]}` illustrates syntax; the `...` is a
        // placeholder, not prose that wants `\dots`. Skip description commands.
        // A pgffor range (`\foreach \x in {0,20,...,350}`) uses `...` as the loop
        // range operator; `\dots` would break the loop.
        if super::in_describe_argument(tok) || super::in_foreach_range(tok) {
            return;
        }
        let base = usize::from(tok.text_range().start());
        let in_math = match ctx.mode_at(base) {
            crate::semantic::Mode::Math => true,
            crate::semantic::Mode::Text => false,
            crate::semantic::Mode::Unknown => return,
        };
        let bytes = text.as_bytes();

        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'.' {
                i += 1;
                continue;
            }
            let run_start = i;
            while i < bytes.len() && bytes[i] == b'.' {
                i += 1;
            }
            if i - run_start < 3 {
                continue;
            }
            let run_end = i;
            if run_end - run_start == 3 && in_pgfplots_range(tok, run_start, run_end) {
                continue;
            }
            // A single space keeps `\dots`/`\ldots` from gluing onto a directly
            // following ASCII letter; TeX absorbs it, so meaning is preserved.
            let needs_space = text[run_end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic());
            let (command, applicability) = if in_math {
                (math_command(tok, text, run_start, run_end), false)
            } else {
                ("\\dots", true)
            };
            let replacement = if needs_space {
                format!("{command} ")
            } else {
                command.to_owned()
            };
            let start = base + run_start;
            let end = base + run_end;
            let description = format!("Replace `...` with `{command}`");
            let fix = if applicability {
                Fix::safe(start, end, replacement, description)
            } else {
                Fix::unsafe_(start, end, replacement, description)
            };
            let message = if in_math {
                format!(
                    "literal `...` ellipsis; use `{command}` in math (`\\ldots` for lists, `\\cdots` for operator chains)"
                )
            } else {
                "literal `...` ellipsis; use `\\dots`".to_owned()
            };
            sink.push(Diagnostic {
                rule: self.id(),
                severity: self.default_severity(),
                path: PathBuf::new(),
                start,
                end,
                message,
                fix: Some(fix),
                related: Vec::new(),
            });
        }
    }
}

/// Recognize a comma-delimited range operator in an `\addplot` sample list.
/// Attached options already have unknown mode. After a suffix, the brackets
/// and value groups are siblings and inherit the surrounding mode.
fn in_pgfplots_range(tok: &SyntaxToken, start: usize, end: usize) -> bool {
    let Some(value) = tok.parent().filter(|node| node.kind() == SyntaxKind::GROUP) else {
        return false;
    };
    let neighbor = |direction| {
        tok.siblings_with_tokens(direction)
            .skip(1)
            .find(|element| !is_trivia(element.kind()))
            .and_then(SyntaxElement::into_token)
    };
    let text = tok.text();
    let follows_comma = text[..start].ends_with(',')
        || (start == 0 && neighbor(Prev).is_some_and(|token| token.text().ends_with(',')));
    let precedes_comma = text[end..].starts_with(',')
        || (end == text.len() && neighbor(Next).is_some_and(|token| token.text().starts_with(',')));
    follows_comma && precedes_comma && is_pgfplots_samples_value(&value)
}

fn is_pgfplots_samples_value(value: &SyntaxNode) -> bool {
    // Read the key back to its entry separator. Commas can share a WORD with
    // the first part of the key (e.g. "mark=none,samples").
    let mut previous = value.siblings_with_tokens(Prev).skip(1).peekable();
    let mut key_tokens = Vec::new();
    let mut key = String::new();
    while let Some(element) = previous.next_if(|element| element.kind() != SyntaxKind::L_BRACKET) {
        match element.kind() {
            SyntaxKind::WORD | SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE => {
                let token = element.into_token().unwrap();
                if let Some((_, tail)) = token.text().rsplit_once(',') {
                    key.push_str(tail);
                    break;
                }
                key_tokens.push(token);
            }
            SyntaxKind::COMMENT => {}
            _ => return false,
        }
    }
    for token in key_tokens.into_iter().rev() {
        key.push_str(token.text());
    }
    if !key
        .trim_end()
        .strip_suffix('=')
        .is_some_and(|name| name.split_whitespace().eq(["samples", "at"]))
    {
        return false;
    }

    let is_bracket = |element: &SyntaxElement| {
        matches!(
            element.kind(),
            SyntaxKind::L_BRACKET | SyntaxKind::R_BRACKET
        )
    };
    if !previous
        .find(is_bracket)
        .is_some_and(|open| open.kind() == SyntaxKind::L_BRACKET)
        || !value
            .siblings_with_tokens(Next)
            .skip(1)
            .find(is_bracket)
            .is_some_and(|close| close.kind() == SyntaxKind::R_BRACKET)
    {
        return false;
    }

    let mut prefix = previous.filter(|element| !is_trivia(element.kind()));
    let suffix = prefix.next().and_then(SyntaxElement::into_token);
    if !suffix.is_some_and(|token| {
        token.kind() == SyntaxKind::WORD && matches!(token.text(), "+" | "3" | "3+")
    }) {
        return false;
    }
    prefix
        .next()
        .and_then(SyntaxElement::into_node)
        .is_some_and(|command| {
            command.kind() == SyntaxKind::COMMAND
                && !command
                    .children()
                    .any(|child| matches!(child.kind(), SyntaxKind::GROUP | SyntaxKind::OPTIONAL))
                && command_name(&command).is_some_and(|name| name == "addplot")
        })
}

/// Pick `\cdots` vs `\ldots` for a math dot run from its neighboring atoms: an
/// operator or relation on either side (`a + ... + b`, `x = ... = y`) reads as a
/// centered `\cdots`; anything else (comma lists, juxtaposition) defaults to the
/// baseline `\ldots`. A heuristic — hence the `Unsafe` fix.
fn math_command(tok: &SyntaxToken, text: &str, run_start: usize, run_end: usize) -> &'static str {
    let before = if run_start > 0 {
        text[..run_start].chars().next_back().map(math_char_info)
    } else {
        neighbor_atom(tok.prev_token(), SyntaxToken::prev_token, true)
    };
    let after = if run_end < text.len() {
        text[run_end..].chars().next().map(math_char_info)
    } else {
        neighbor_atom(tok.next_token(), SyntaxToken::next_token, false)
    };
    if is_operator(before) || is_operator(after) {
        "\\cdots"
    } else {
        "\\ldots"
    }
}

/// Walk `step` from `first`, skipping trivia, and classify the boundary atom of
/// the first content token.
fn neighbor_atom(
    first: Option<SyntaxToken>,
    step: fn(&SyntaxToken) -> Option<SyntaxToken>,
    last: bool,
) -> Option<MathAtomInfo> {
    let mut cur = first;
    while let Some(tok) = cur {
        match tok.kind() {
            SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE | SyntaxKind::COMMENT => {
                cur = step(&tok);
            }
            _ => {
                let element = SyntaxElement::Token(tok);
                let atom = if last {
                    math_atoms(&element).last()
                } else {
                    math_atoms(&element).next()
                }?;
                return Some(MathAtomInfo {
                    class: atom.class,
                    delimiter: atom.delimiter,
                });
            }
        }
    }
    None
}

/// Whether an atom is a binary operator or relation that reads as a
/// centered-dots (`\cdots`) context.
fn is_operator(atom: Option<MathAtomInfo>) -> bool {
    atom.is_some_and(|atom| matches!(atom.class, MathClass::Bin | MathClass::Rel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linter::diagnostic::Applicability;
    use crate::linter::fix::apply_fixes;
    use crate::parser::parse;
    use crate::semantic::SemanticModel;

    fn findings(src: &str) -> Vec<Diagnostic> {
        let root = SyntaxNode::new_root(parse(src).green);
        let model = SemanticModel::build(&root);
        let ctx = RuleContext::new(
            std::path::Path::new("x.tex"),
            &root,
            &model,
            None,
            None,
            None,
        );
        let mut out = Vec::new();
        for el in root.descendants_with_tokens() {
            if Ellipsis.interests().contains(&el.kind()) {
                Ellipsis.check(&el, &ctx, &mut out);
            }
        }
        out
    }

    #[test]
    fn flags_text_ellipsis_with_safe_dots_fix() {
        let src = "one, two, ...\n";
        let out = findings(src);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].rule, "ellipsis");
        // Caret on just the three dots (bytes 10..13).
        assert_eq!((out[0].start, out[0].end), (10, 13));
        let fix = out[0].fix.as_ref().expect("a fix");
        assert_eq!(fix.applicability, Applicability::Safe);
        assert_eq!(fix.edits[0].content, "\\dots");
        assert_eq!(
            apply_fixes(src, std::slice::from_ref(fix), false).output,
            "one, two, \\dots\n"
        );
    }

    #[test]
    fn adds_space_before_following_letter() {
        let src = "foo...bar\n";
        let out = findings(src);
        assert_eq!(out.len(), 1);
        // Dots at bytes 3..6 inside the `foo...bar` word.
        assert_eq!((out[0].start, out[0].end), (3, 6));
        let fix = out[0].fix.as_ref().expect("a fix");
        assert_eq!(fix.edits[0].content, "\\dots ");
        assert_eq!(
            apply_fixes(src, std::slice::from_ref(fix), false).output,
            "foo\\dots bar\n"
        );
    }

    #[test]
    fn math_operator_neighbor_picks_cdots_unsafe() {
        let src = "$a + ... + b$\n";
        let out = findings(src);
        assert_eq!(out.len(), 1);
        let fix = out[0].fix.as_ref().expect("a fix");
        assert_eq!(fix.applicability, Applicability::Unsafe);
        assert_eq!(fix.edits[0].content, "\\cdots");
        // Unsafe fix is skipped without the opt-in, applied with it.
        assert_eq!(
            apply_fixes(src, std::slice::from_ref(fix), false).applied,
            0
        );
        assert_eq!(
            apply_fixes(src, std::slice::from_ref(fix), true).output,
            "$a + \\cdots + b$\n"
        );
    }

    #[test]
    fn generated_unicode_and_command_operators_pick_cdots() {
        for src in ["$a⊕...⊕b$\n", "$a \\boxplus ... \\boxplus b$\n"] {
            let out = findings(src);
            assert_eq!(out.len(), 1, "source: {src:?}; got: {out:?}");
            assert_eq!(out[0].fix.as_ref().unwrap().edits[0].content, "\\cdots");
        }
    }

    #[test]
    fn ordinary_slash_neighbor_defaults_to_ldots() {
        let out = findings("$a/.../b$\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].fix.as_ref().unwrap().edits[0].content, "\\ldots");
    }

    #[test]
    fn math_comma_list_picks_ldots() {
        // `a,...,b` lexes as one WORD; the in-token comma neighbors pick `\ldots`.
        let out = findings("$a,...,b$\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].fix.as_ref().unwrap().edits[0].content, "\\ldots");
    }

    #[test]
    fn math_letter_neighbors_default_to_ldots_with_space() {
        // `1...n`: neither neighbor is an operator -> `\ldots`, and the trailing
        // `n` forces a space so the control word does not glue.
        let out = findings("$1...n$\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].fix.as_ref().unwrap().edits[0].content, "\\ldots ");
    }

    #[test]
    fn two_dots_are_not_flagged() {
        assert!(findings("wait.. what\n").is_empty());
    }

    #[test]
    fn existing_commands_are_clean() {
        assert!(findings("a\\dots b and $x_1,\\ldots,x_n$\n").is_empty());
    }

    #[test]
    fn flags_each_run() {
        assert_eq!(findings("a... b...\n").len(), 2);
    }

    #[test]
    fn foreach_range_is_left_alone() {
        // pgffor's `...` range operator, not prose; `\dots` would break the loop.
        assert!(findings("\\foreach \\x in {0,20,...,350} {a}\n").is_empty());
        assert!(findings("\\foreach \\x in {1,...,10}\n").is_empty());
        // Paired variables (`\x/\y`) and an `[options]` group in the header.
        assert!(findings("\\foreach \\x/\\y in {1/2,...,9/10}\n").is_empty());
        assert!(findings("\\foreach \\x [count=\\i] in {0,...,5}\n").is_empty());
    }

    #[test]
    fn foreach_body_dots_are_still_flagged() {
        // The gate anchors on the `in` keyword, so the loop *body* group (real
        // text) is not suppressed.
        assert_eq!(findings("\\foreach \\x in {1,2,3} {so on...}\n").len(), 1);
    }

    #[test]
    fn plain_range_group_without_foreach_still_flags() {
        // No `\foreach` header, so this is ordinary text, not a loop range.
        assert_eq!(findings("in {1,2,...,9}\n").len(), 1);
    }

    #[test]
    fn pgfplots_samples_at_ranges_are_left_alone() {
        for command in [
            r"\addplot",
            r"\addplot+",
            r"\addplot+ ",
            r"\addplot3",
            r"\addplot3+",
        ] {
            let src = format!(
                "\\begin{{axis}}\n\
                 {command}[mark=none,samples at={{0,1,...,10}}] {{x^2}};\n\
                 {command}[mark={{none}}, samples at = {{0,1, ... , 10}}] {{x^2}};\n\
                 \\end{{axis}}\n"
            );
            assert!(findings(&src).is_empty(), "{command}");
        }
    }

    #[test]
    fn pgfplots_prose_ellipses_are_still_flagged() {
        let src = "\\begin{axis}\n\
                   \\addplot+[samples at={0,1,...,10}, title={One, two, ..., ten}] {x^2};\n\
                   \\end{axis}\n\
                   Elsewhere, samples at={one, two, ..., ten}.\n";
        let out = findings(src);
        assert_eq!(
            out.iter().map(|d| d.start).collect::<Vec<_>>(),
            src.match_indices("...")
                .skip(1)
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn describe_command_placeholders_are_skipped() {
        // `[...]` in a `\DescribeMacro` illustrates syntax, not prose.
        assert!(findings("\\DescribeMacro{\\foo[...]}\n").is_empty());
        assert!(findings("\\DescribeEnv{env[...]}\n").is_empty());
        // Ordinary text right after still flags.
        assert_eq!(findings("\\DescribeMacro{\\foo} and so...\n").len(), 1);
    }
}
