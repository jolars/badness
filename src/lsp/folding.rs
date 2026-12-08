//! Fold multi-line sections, environments, and runs of standalone comments.

use lsp_types::{FoldingRange, FoldingRangeKind};
use rowan::{GreenNodeData, Language as _, NodeOrToken, TextSize};

use crate::semantic::outline::section_ranges;
use crate::syntax::{BadnessLang, SyntaxKind, SyntaxNode};
use crate::text::LineIndex;

/// The foldable regions of an already-parsed LaTeX `root`. `idx` must index the
/// same buffer `root` was parsed from.
pub(crate) fn folding_ranges(root: &SyntaxNode, idx: &LineIndex) -> Vec<FoldingRange> {
    let mut ranges = Vec::new();

    for range in section_ranges(root) {
        // The end is exclusive. Keep the next heading out of the fold.
        emit(
            &mut ranges,
            idx.byte_to_line(range.start().into()),
            idx.byte_to_line(usize::from(range.end()) - 1),
            None,
        );
    }

    collect_syntax_folds(root, idx, &mut ranges);
    ranges
}

/// Read environments and standalone comments together from the green tree,
/// carrying the byte offset so no syntax cursors are needed for this pass.
fn collect_syntax_folds(root: &SyntaxNode, idx: &LineIndex, ranges: &mut Vec<FoldingRange>) {
    let mut standalone: Vec<u32> = Vec::new();
    let mut code_on_line = false;
    let mut offset = root.text_range().start();
    let mut stack = vec![root.green().children()];
    while let Some(children) = stack.last_mut() {
        match children.next() {
            Some(NodeOrToken::Node(node)) => {
                if node.kind() == SyntaxKind::ENVIRONMENT.into() {
                    emit(
                        ranges,
                        idx.byte_to_line(environment_start(node, offset).into()),
                        idx.byte_to_line((offset + node.text_len()).into()),
                        None,
                    );
                }
                stack.push(node.children());
            }
            Some(NodeOrToken::Token(token)) => {
                match BadnessLang::kind_from_raw(token.kind()) {
                    SyntaxKind::NEWLINE => code_on_line = false,
                    SyntaxKind::COMMENT if !code_on_line => {
                        standalone.push(idx.byte_to_line(offset.into()));
                    }
                    SyntaxKind::WHITESPACE | SyntaxKind::COMMENT => {}
                    _ => code_on_line = true,
                }
                offset += token.text_len();
            }
            None => {
                stack.pop();
            }
        }
    }

    for lines in standalone.chunk_by(|previous, next| *next == previous + 1) {
        if let [start, .., end] = lines {
            emit(ranges, *start, *end, Some(FoldingRangeKind::Comment));
        }
    }
}

/// Leading comments belong to the environment node. Start at its opener so
/// they can fold independently.
fn environment_start(node: &GreenNodeData, start: TextSize) -> TextSize {
    let mut offset = start;
    for child in node.children() {
        if child.kind() == SyntaxKind::BEGIN.into() {
            return offset;
        }
        offset += child.text_len();
    }
    start
}

/// Push a fold spanning `[start_line, end_line]`, dropping single-line spans.
fn emit(
    ranges: &mut Vec<FoldingRange>,
    start_line: u32,
    end_line: u32,
    kind: Option<FoldingRangeKind>,
) {
    if end_line > start_line {
        ranges.push(FoldingRange {
            start_line,
            end_line,
            kind,
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn folds(src: &str) -> Vec<FoldingRange> {
        let root = SyntaxNode::new_root(parse(src).green);
        let idx = LineIndex::new(src);
        folding_ranges(&root, &idx)
    }

    /// A `(start_line, end_line, kind)` triple for terse assertions.
    fn triples(ranges: &[FoldingRange]) -> Vec<(u32, u32, Option<FoldingRangeKind>)> {
        ranges
            .iter()
            .map(|r| (r.start_line, r.end_line, r.kind.clone()))
            .collect()
    }

    #[test]
    fn sibling_sections_fold_each_to_before_next() {
        // line 0: \section{A}, 1: text, 2: \section{B}, 3: more
        let src = "\\section{A}\ntext\n\\section{B}\nmore\n";
        let t = triples(&folds(src));
        assert!(t.contains(&(0, 1, None)), "section A folds 0..1, got {t:?}");
        assert!(t.contains(&(2, 3, None)), "section B folds 2..3, got {t:?}");
    }

    #[test]
    fn nested_subsection_folds_within_section() {
        // 0: \section{A}, 1: \subsection{B}, 2: body, 3: \section{C}
        let src = "\\section{A}\n\\subsection{B}\nbody\n\\section{C}\nx\n";
        let t = triples(&folds(src));
        // A spans to just before C (line 2), B spans to the same body line.
        assert!(t.contains(&(0, 2, None)), "section A, got {t:?}");
        assert!(t.contains(&(1, 2, None)), "subsection B, got {t:?}");
    }

    #[test]
    fn single_line_section_does_not_fold() {
        let src = "\\section{A}\n";
        assert!(folds(src).is_empty());
    }

    #[test]
    fn last_section_runs_to_eof() {
        let src = "\\section{A}\nl1\nl2\n";
        let t = triples(&folds(src));
        assert!(t.contains(&(0, 2, None)), "got {t:?}");
    }

    #[test]
    fn section_inside_theorem_ends_with_theorem() {
        let src =
            "\\section{Outer}\n\\begin{theorem}\n\\section{Inner}\nbody\n\\end{theorem}\nmore\n";
        assert_eq!(
            triples(&folds(src)),
            vec![(0, 5, None), (2, 4, None), (1, 4, None)]
        );
    }

    #[test]
    fn multiline_environment_folds() {
        let src = "\\begin{itemize}\n\\item x\n\\end{itemize}\n";
        let t = triples(&folds(src));
        assert!(t.contains(&(0, 2, None)), "itemize folds 0..2, got {t:?}");
    }

    #[test]
    fn single_line_environment_does_not_fold() {
        let src = "\\begin{a}x\\end{a}\n";
        assert!(folds(src).is_empty());
    }

    #[test]
    fn comment_run_folds_as_comment() {
        // 0,1,2 are standalone comments; 3 is code.
        let src = "% a\n% b\n% c\ntext\n";
        let t = triples(&folds(src));
        assert_eq!(t, vec![(0, 2, Some(FoldingRangeKind::Comment))]);
    }

    #[test]
    fn single_comment_does_not_fold() {
        let src = "% lonely\ntext\n";
        assert!(folds(src).is_empty());
    }

    #[test]
    fn leading_comments_fold_separately_from_their_construct() {
        // The `%` run binds into the following ENVIRONMENT/COMMAND node, but each
        // construct must fold from its own `\begin`/`\section` line, leaving the
        // comment run as its own fold.
        let src = "% a\n% b\n\\begin{itemize}\n\\item x\n\\end{itemize}\n";
        let t = triples(&folds(src));
        assert!(
            t.contains(&(0, 1, Some(FoldingRangeKind::Comment))),
            "comment run, got {t:?}"
        );
        assert!(t.contains(&(2, 4, None)), "itemize from \\begin, got {t:?}");

        let src = "% a\n% b\n\\section{A}\nbody\nmore\n";
        let t = triples(&folds(src));
        assert!(
            t.contains(&(0, 1, Some(FoldingRangeKind::Comment))),
            "comment run, got {t:?}"
        );
        assert!(t.contains(&(2, 4, None)), "section from heading, got {t:?}");
    }

    #[test]
    fn trailing_comment_does_not_join_a_run() {
        // A trailing comment after code is not standalone, so the two `%` lines do
        // not form a run.
        let src = "code % a\n% b\nmore\n";
        assert!(folds(src).is_empty(), "got {:?}", triples(&folds(src)));
    }

    #[test]
    fn comment_runs_respect_line_endings_and_verbatim() {
        let src = "  % first 😀\r\n\t% second\r\\begin{verbatim}\n% literal\n% still literal\n\\end{verbatim}\n\n% last\n% line";
        assert_eq!(
            triples(&folds(src)),
            vec![
                (2, 5, None),
                (0, 1, Some(FoldingRangeKind::Comment)),
                (7, 8, Some(FoldingRangeKind::Comment)),
            ]
        );
    }
}
