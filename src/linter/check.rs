//! The lint driver: run every rule over one file, drop suppressed findings,
//! stamp paths, and sort. The single entry point both `badness lint` (CLI) and
//! the language server call.

use std::path::Path;

use crate::declarations::ResolvedDeclarations;
use crate::parser::{LexConfig, parse_with_declarations};
use crate::project::{CitationResolution, LabelResolution, ResolvedPackageOptions};
use crate::semantic::SemanticModel;
use crate::syntax::SyntaxNode;

use super::diagnostic::Diagnostic;
use super::rules::{
    RuleContext, RuleRegistry, StreamVisitor, fixable_registry,
    is_unsuppressible_suppression_meta_rule, registry,
};
use super::suppression::SuppressionMap;

/// Parse a file and return both syntax errors and lint findings. Pass the
/// file's lexical configuration and project declarations so linting sees
/// the same syntax as formatting. Cross-file checks need the project facts
/// accepted by [`lint_document`].
pub fn check_document(
    path: &Path,
    text: &str,
    config: impl Into<LexConfig>,
    declared: &ResolvedDeclarations,
) -> Vec<Diagnostic> {
    let parsed = parse_with_declarations(text, config, declared);
    let mut diagnostics: Vec<Diagnostic> = parsed
        .errors()
        .iter()
        .map(|err| Diagnostic::from_parse(path.to_path_buf(), err))
        .collect();
    let root = parsed.syntax();
    let model = SemanticModel::build_with_declarations(&root, declared);
    diagnostics.extend(lint_document(path, &root, &model, None, None, None));
    diagnostics
}

/// Collect fixable findings for one round of the fix loop. Report-only
/// rules and parse diagnostics are handled by the final reporting pass.
pub fn check_document_fixable(
    path: &Path,
    text: &str,
    config: impl Into<LexConfig>,
    declared: &ResolvedDeclarations,
) -> Vec<Diagnostic> {
    let parsed = parse_with_declarations(text, config, declared);
    let root = parsed.syntax();
    let model = SemanticModel::build_with_declarations(&root, declared);
    lint_with(fixable_registry(), path, &root, &model, None, None, None)
}

/// Lint a file from its existing tree and semantic model. Both must match
/// `path`. Pass `None` for any unavailable project facts so the rules that
/// depend on them remain inactive.
///
/// The driver removes suppressed findings, sets their file path, and sorts
/// by source position.
pub fn lint_document(
    path: &Path,
    root: &SyntaxNode,
    model: &SemanticModel,
    resolution: Option<&dyn LabelResolution>,
    citations: Option<&dyn CitationResolution>,
    packages: Option<&ResolvedPackageOptions>,
) -> Vec<Diagnostic> {
    lint_with(
        registry(),
        path,
        root,
        model,
        resolution,
        citations,
        packages,
    )
}

/// The shared driver, generic over which [`RuleRegistry`] to run - the full set
/// ([`registry`]) for reporting, or the fix-emitting subset ([`fixable_registry`])
/// for the `--fix` loop. Borrowing a cached registry means the dispatch table is
/// built once, not once per file (nor once per project file).
fn lint_with(
    reg: &RuleRegistry,
    path: &Path,
    root: &SyntaxNode,
    model: &SemanticModel,
    resolution: Option<&dyn LabelResolution>,
    citations: Option<&dyn CitationResolution>,
    packages: Option<&ResolvedPackageOptions>,
) -> Vec<Diagnostic> {
    let ctx = RuleContext::new(path, root, model, resolution, citations, packages);
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    let mut visitors: Vec<Box<dyn StreamVisitor>> =
        reg.rules.iter().filter_map(|r| r.stream()).collect();

    // Visit tokens as well as nodes so rules can subscribe to words and
    // comments without starting their own traversal.
    if reg.any_node_rules || !visitors.is_empty() {
        for el in root.descendants_with_tokens() {
            for &i in &reg.by_kind[el.kind() as usize] {
                reg.rules[i].check(&el, &ctx, &mut diagnostics);
            }
            for v in &mut visitors {
                v.visit(&el, &ctx, &mut diagnostics);
            }
        }
    }
    for v in &mut visitors {
        v.finish(&ctx, &mut diagnostics);
    }

    for rule in &reg.rules {
        rule.check_file(&ctx, &mut diagnostics);
    }

    let suppress = SuppressionMap::from_suppressions(&ctx.suppressions);
    diagnostics.retain(|d| {
        is_unsuppressible_suppression_meta_rule(d.rule)
            || !suppress.is_suppressed(d.rule, d.start, d.end)
    });

    for d in &mut diagnostics {
        d.path = path.to_path_buf();
    }
    diagnostics.sort_by_key(|d| (d.start, d.end, d.rule));
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn lint(src: &str) -> Vec<Diagnostic> {
        let root = parse(src).syntax();
        let model = SemanticModel::build(&root);
        lint_document(Path::new("x.tex"), &root, &model, None, None, None)
    }

    fn rules_of(src: &str) -> Vec<&'static str> {
        lint(src).iter().map(|d| d.rule).collect()
    }

    #[test]
    fn input_boundaries_exclude_inactive_commands_from_lint() {
        for end in [r"\begin{document}\end{document}", r"\endinput"] {
            let src = format!("\\label{{a}}\n{end}\n\\label{{a}}\\bf x\n");
            assert!(rules_of(&src).is_empty());
        }
        assert_eq!(
            rules_of("\\endinput {\\bf x}\n{\\bf y}"),
            vec!["deprecated-command"]
        );
    }

    #[test]
    fn collects_both_rule_families() {
        // A duplicate label and a deprecated switch, sorted by position.
        let rules = rules_of("\\label{a}\\label{a}\n{\\bf x}\n");
        assert_eq!(rules, vec!["duplicate-label", "deprecated-command"]);
    }

    #[test]
    fn node_directive_suppresses_following_command() {
        let out = lint("% badness-lint skip deprecated-command: legacy\n{\\bf x}\n");
        assert!(out.is_empty(), "expected suppression, got: {out:?}");
    }

    #[test]
    fn node_directive_only_targets_named_rule() {
        // The directive names a different rule, so the `\bf` is still reported.
        let out = lint("% badness-lint skip duplicate-label: nope\n{\\bf x}\n");
        assert_eq!(rules_of_diags(&out), vec!["deprecated-command"]);
    }

    #[test]
    fn node_directive_does_not_leak_past_first_target() {
        // Only the first block is suppressed; a later `\it` still fires.
        let out = lint("% badness-lint skip deprecated-command: legacy\n{\\bf x}\n\n{\\it y}\n");
        assert_eq!(rules_of_diags(&out), vec!["deprecated-command"]);
    }

    #[test]
    fn node_directive_suppresses_construct_with_arguments() {
        // A directive before a bare command can be the command's leading
        // `DOC_COMMENT` child, so suppression must recognize that placement.
        let out = lint(
            "\\usepackage{amsmath}\n\
             % badness-lint skip duplicate-package: legacy, loaded twice on purpose\n\
             \\usepackage{amsmath}\n",
        );
        assert!(out.is_empty(), "expected suppression, got: {out:?}");
    }

    #[test]
    fn node_directive_suppresses_diagnostic_inside_argument() {
        let out =
            lint("% badness-lint skip dash-length: interval, not a numeric range\n\\cline{2-7}\n");
        assert!(out.is_empty(), "expected suppression, got: {out:?}");
    }

    #[test]
    fn file_directive_suppresses_all_occurrences() {
        let out = lint("% badness-lint skip-file deprecated-command: legacy\n{\\bf x}\n{\\it y}\n");
        assert!(
            out.is_empty(),
            "expected file-wide suppression, got: {out:?}"
        );
    }

    fn rules_of_diags(diags: &[Diagnostic]) -> Vec<&'static str> {
        diags.iter().map(|d| d.rule).collect()
    }
}
