//! LaTeX parsing and lexical options shared with the parser crate.

pub use badness_parser::parser::{
    LatexFlavor, LexConfig, Parse, SyntaxError, Token, lex, parse, parse_with_declarations,
    parse_with_flavor, reconstruct,
};
