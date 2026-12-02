//! `redundant-script-braces` flags scripts such as `x^{2}` and `y_{\alpha}`.
//!
//! TeX expands commands while scanning an unbraced script. A lone control word
//! may require a braced field or produce more math material than the field will
//! consume. Even a literal can expand, such as LaTeX's math-active apostrophe.
//! Only admit characters and commands with known behavior under standard LaTeX
//! definitions, and check the token boundary before deleting the braces.

use std::path::PathBuf;

use crate::parser::lexer::is_word_char;
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

use crate::linter::diagnostic::{Diagnostic, Edit, Fix, Severity};

use super::{Example, Rule, RuleContext};

const EXAMPLES: &[Example] = &[Example {
    caption: "Redundant braces around a single-token script argument:",
    source: "$x^{2}$ and $y_{\\alpha}$\n",
}];

pub struct RedundantScriptBraces;

impl Rule for RedundantScriptBraces {
    fn id(&self) -> &'static str {
        "redundant-script-braces"
    }

    fn emits_fix(&self) -> bool {
        true
    }

    fn default_severity(&self) -> Severity {
        // Cosmetic and extremely common (`x^{2}`); the lowest on-by-default level
        // so it drives `--fix`/code-actions without flooding math-heavy documents.
        Severity::Hint
    }

    fn description(&self) -> &'static str {
        "Flag braces that can be safely removed from a subscript or superscript, as in \
         `x^{2}` or `y_{\\alpha}`. The rule checks single ASCII letters, digits, `*`, \
         and a small set of commands with known LaTeX definitions. The autofix deletes \
         the two braces.\n\nThe rule leaves braces in place when removing them would \
         join adjacent tokens, as in `y_{\\alpha}b`, or when TeX may need the braces \
         to keep the expansion inside the script, as in `y_{\\neq}`."
    }

    fn examples(&self) -> &'static [Example] {
        EXAMPLES
    }

    fn interests(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SUBSCRIPT, SyntaxKind::SUPERSCRIPT]
    }

    fn check(&self, el: &SyntaxElement, ctx: &RuleContext<'_>, sink: &mut Vec<Diagnostic>) {
        let Some(script) = el.as_node() else {
            return;
        };
        if !ctx.in_math(usize::from(script.text_range().start())) {
            return;
        }
        let Some(group) = script
            .children()
            .find(|n| n.kind() == SyntaxKind::GROUP)
            .filter(|group| strippable_script_arg(group, ctx))
        else {
            return;
        };
        let Some(fix) = strip_braces_fix(&group) else {
            return;
        };
        let range = group.text_range();
        sink.push(Diagnostic {
            rule: self.id(),
            severity: self.default_severity(),
            path: PathBuf::new(),
            start: usize::from(range.start()),
            end: usize::from(range.end()),
            message: "redundant braces around a single-token script argument".to_owned(),
            fix: Some(fix),
            related: Vec::new(),
        });
    }
}

/// Delete the opening and closing braces atomically. Returns `None` if either
/// brace is missing.
fn strip_braces_fix(group: &SyntaxNode) -> Option<Fix> {
    let mut lbrace = None;
    let mut rbrace = None;
    for el in group.children_with_tokens() {
        if let SyntaxElement::Token(t) = el {
            match t.kind() {
                SyntaxKind::L_BRACE => lbrace = Some(t.text_range()),
                SyntaxKind::R_BRACE => rbrace = Some(t.text_range()),
                _ => {}
            }
        }
    }
    let (l, r) = (lbrace?, rbrace?);
    Some(Fix::safe_edits(
        vec![
            Edit::new(l.start().into(), l.end().into(), ""),
            Edit::new(r.start().into(), r.end().into(), ""),
        ],
        "Remove redundant braces",
    ))
}

fn strippable_script_arg(group: &SyntaxNode, ctx: &RuleContext<'_>) -> bool {
    let mut inner = group.children_with_tokens().filter(|el| {
        !matches!(
            el.kind(),
            SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::WHITESPACE
                | SyntaxKind::NEWLINE
        )
    });
    let Some(only) = inner.next() else {
        return false; // empty `{}` - nothing to strip
    };
    if inner.next().is_some() {
        return false; // more than one token between the braces
    }
    match only {
        SyntaxElement::Token(t)
            if t.kind() == SyntaxKind::WORD
                && matches!(
                    t.text().as_bytes(),
                    [b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*']
                ) =>
        {
            next_char_safe_after(group, false)
        }
        SyntaxElement::Node(n) if is_strippable_control_word(&n, ctx) => {
            next_char_safe_after(group, true)
        }
        _ => false,
    }
}

/// The stock definitions are ordinary math characters in both LaTeX and unicode-math.
fn is_strippable_control_word(node: &SyntaxNode, ctx: &RuleContext<'_>) -> bool {
    if node.kind() != SyntaxKind::COMMAND {
        return false;
    }
    let mut children = node.children_with_tokens();
    let first_is_control_word = matches!(
        children.next(),
        Some(SyntaxElement::Token(t)) if t.kind() == SyntaxKind::CONTROL_WORD
    );
    if !first_is_control_word || children.next().is_some() {
        return false;
    }
    crate::ast::command_name(node).is_some_and(|name| {
        matches!(name.as_str(), "alpha" | "infty")
            && ctx.user_definitions().command(&name).is_none()
    })
}

/// Check the token boundary in the raw edit, before any formatting.
fn next_char_safe_after(group: &SyntaxNode, control_word: bool) -> bool {
    let Some(next) = group.last_token().and_then(|t| t.next_token()) else {
        return true;
    };
    match next.text().chars().next() {
        None => true,
        // Unicode engines can tokenize non-ASCII letters as part of the name.
        // Also allow for letter catcodes under \makeatletter and \ExplSyntaxOn.
        Some(c) if control_word => {
            !c.is_alphabetic()
                && !matches!(c, '@' | ':')
                && (c != '_' || next.kind() == SyntaxKind::UNDERSCORE)
        }
        Some(c) => !is_word_char(c),
    }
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
            if RedundantScriptBraces.interests().contains(&el.kind()) {
                RedundantScriptBraces.check(&el, &ctx, &mut out);
            }
        }
        out
    }

    fn fixed(src: &str) -> String {
        let out = findings(src);
        let fixes: Vec<_> = out.iter().filter_map(|d| d.fix.clone()).collect();
        apply_fixes(src, &fixes, false).output
    }

    #[test]
    fn strips_single_word_and_control_word() {
        let out = findings("$x^{2}$ and $y_{\\alpha}$\n");
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|d| d.rule == "redundant-script-braces"));
        assert!(
            out.iter()
                .all(|d| d.fix.as_ref().unwrap().applicability == Applicability::Safe)
        );
        assert_eq!(
            fixed("$x^{2}$ and $y_{\\alpha}$\n"),
            "$x^2$ and $y_\\alpha$\n"
        );
    }

    #[test]
    fn keeps_multichar_argument() {
        assert!(findings("$x^{ab}$\n").is_empty());
        assert!(findings("$x^{n+1}$\n").is_empty());
    }

    #[test]
    fn keeps_when_a_following_word_char_would_glue() {
        assert!(findings("$x^{2}y$\n").is_empty());
        assert!(findings("$x^{2}-3$\n").is_empty());
        assert!(findings("$y_{i}<z$\n").is_empty());
    }

    #[test]
    fn keeps_control_word_before_letter() {
        // `\alphab` is one control word.
        assert!(findings("$y_{\\alpha}b$\n").is_empty());
        assert!(findings("\\makeatletter\n$y_{\\alpha}@$\n").is_empty());
        assert!(findings("$y_{\\alpha}β$\n").is_empty());
        assert!(findings("\\ExplSyntaxOn\n$x^{\\alpha}_name$\n").is_empty());
    }

    #[test]
    fn keeps_named_math_operators() {
        // LaTeX's named operators expand to `\mathop`, which TeX cannot consume
        // as an unbraced script field.
        assert!(findings("$t_{\\max}(x)$ and $x^{\\lim}$\n").is_empty());
    }

    #[test]
    fn keeps_unsafe_literals_and_symbols() {
        assert!(findings(r"$x_{'}$ $x_{\sum}$").is_empty());
    }

    #[test]
    fn keeps_redefined_stock_command() {
        assert!(findings(r"\renewcommand{\alpha}{\Omega\times T} $x_{\alpha}$").is_empty());
    }

    #[test]
    fn strips_control_word_before_nonletter() {
        // `\alpha` ends at the `2`; the strip is safe.
        assert_eq!(fixed("$y_{\\alpha}2$\n"), "$y_\\alpha2$\n");
    }

    #[test]
    fn keeps_empty_group() {
        assert!(findings("$x^{}$\n").is_empty());
    }

    #[test]
    fn safe_before_math_close_and_command() {
        assert_eq!(fixed("$x^{2}\\cdot y$\n"), "$x^2\\cdot y$\n");
    }

    #[test]
    fn works_in_known_math_slots_outside_explicit_math() {
        assert_eq!(fixed("\\frac{x^{2}}{y_{i}}\n"), "\\frac{x^2}{y_i}\n");
    }

    #[test]
    fn stays_out_of_text_and_unknown_arguments() {
        assert!(findings("$\\text{x^{2}} + \\unknown{y_{i}}$\n").is_empty());
    }
}
