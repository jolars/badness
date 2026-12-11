use crate::declarations::ResolvedDeclarations;
use crate::parser::LexConfig;
use crate::semantic::SignatureDb;

use super::{FormatOptions, SentenceOptions};

/// Settings for a LaTeX formatting call.
///
/// Start with [`Self::default`] for ordinary LaTeX with no project context, or
/// [`Self::new`] to supply layout settings. Set the other fields as needed.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct LatexFormatOptions<'a> {
    /// The base style and any domain-specific layout overrides.
    pub layout: FormatOptions,
    /// Lexer settings for entry points that parse source text.
    pub lex_config: LexConfig,
    /// Language and abbreviations for sentence-based wrapping.
    pub sentence: SentenceOptions<'a>,
    /// Exact environment names whose source layout is preserved.
    pub skip_environments: &'a [String],
    /// Project declarations used for parsing and layout. With an already
    /// parsed tree, use the same declarations that were passed to the parser.
    pub declarations: Option<&'a ResolvedDeclarations>,
    /// Additional signatures, such as definitions from loaded local packages.
    /// The formatter uses these during layout. Declarations take precedence
    /// over these signatures, and definitions in the document take precedence
    /// over both.
    pub signatures: Option<&'a SignatureDb>,
}

impl LatexFormatOptions<'_> {
    /// Use the given layout settings with default lexer and sentence settings
    /// and an empty project scope.
    pub fn new(layout: impl Into<FormatOptions>) -> Self {
        Self {
            layout: layout.into(),
            ..Self::default()
        }
    }
}
