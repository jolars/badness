//! The LaTeX formatter lowers a lossless CST to layout instructions in
//! [`core`]. The language-independent printer renders those instructions.

mod beamer;
pub(crate) mod colspec;
pub mod core;
pub(crate) mod ir;
mod options;
pub mod perturb;
pub(crate) mod printer;
pub mod sentence;
pub mod style;

pub use colspec::column_count;
pub use core::{
    FormatError, RangeReplacement, declared_scope, expand_to_document_blocks, format, format_node,
    format_node_range_with_signatures, format_node_range_with_signatures_sentence,
    format_node_selection, format_node_selection_with_options, format_node_with_options,
    format_node_with_signatures, format_node_with_signatures_sentence,
    format_with_declarations_sentence, format_with_options, format_with_style,
    format_with_style_flavored, format_with_style_flavored_sentence,
    format_with_style_flavored_with_signatures,
};
pub use options::LatexFormatOptions;
pub use sentence::SentenceOptions;
pub use style::{CodeWrap, FormatOptions, FormatStyle, ItemIndent, LineEnding, MathWrap, WrapMode};
