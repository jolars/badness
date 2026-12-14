//! LaTeX syntax types shared with the parser crate.

pub use badness_parser::syntax::{BadnessLang, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};
pub(crate) use badness_parser::syntax::{is_collapsible_trivia, is_param_digit, is_trivia};
