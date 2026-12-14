//! The formatting engine for [Badness](https://badness.dev/). It formats LaTeX
//! (`.tex`, `.sty`, `.cls`, `.dtx`, and `.ins`) and BibTeX (`.bib`).
//!
//! Formatting is idempotent and preserves non-trivia tokens. The engine
//! renders layout instructions lowered from the lossless CST in [`badness_parser`].
//!
//! The engine can be embedded in native or WebAssembly applications.
//! With the `serde` feature, [`FormatStyle`] uses the same kebab-case names as
//! `badness.toml`. The `schema` feature enables JSON Schema generation.

pub mod ast;
pub mod bib;
pub mod declarations;
mod directives;
pub mod formatter;
pub mod parser;
pub mod semantic;
pub mod syntax;

pub use formatter::{
    CodeWrap, FormatError, FormatOptions, FormatStyle, ItemIndent, LatexFormatOptions, LineEnding,
    MathWrap, SentenceOptions, WrapMode, format, format_with_options,
};

// Re-export rowan so embedders can name the exact tree types this crate is
// built against without pinning a matching rowan version themselves.
pub use badness_parser::rowan;
