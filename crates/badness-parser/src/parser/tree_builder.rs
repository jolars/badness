//! Builds a rowan green tree from a token stream and a list of parser events.

use rowan::{GreenNode, GreenNodeBuilder};

use crate::parser::events::Event;
use crate::parser::lexer::Token;
use crate::syntax::SyntaxKind;

/// Replay `events` against the lexer tokens and source slices to construct a
/// green tree wrapped in a single `ROOT` node.
pub(crate) fn build_tree(input: &str, tokens: &[Token], events: &[Event], end: usize) -> GreenNode {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(SyntaxKind::ROOT.into());
    for event in events {
        match *event {
            Event::Start(kind) => builder.start_node(kind.into()),
            Event::Tok(idx) => {
                let tok = &tokens[idx];
                builder.token(tok.kind.into(), &tok.text);
            }
            Event::SubTok(range) => {
                builder.token(SyntaxKind::WORD.into(), &input[range]);
            }
            Event::Finish => builder.finish_node(),
        }
    }
    if end < input.len() {
        builder.token(SyntaxKind::INACTIVE.into(), &input[end..]);
    }
    builder.finish_node();
    builder.finish()
}
