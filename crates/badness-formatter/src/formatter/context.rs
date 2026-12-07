//! Per-run formatter context: bundles the active [`FormatStyle`] with the
//! sentence-mode language options and the indent/width helpers the lowering
//! passes lean on.

use super::sentence::SentenceOptions;
use super::style::{FormatOptions, FormatStyle};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct FormatContext<'a> {
    options: FormatOptions,
    /// Sentence segmentation options for the sentence and semantic wrap modes.
    /// Borrowing the merged abbreviations lets [`FormatStyle`] remain `Copy`.
    sentence: SentenceOptions<'a>,
}

#[allow(dead_code)]
impl FormatContext<'static> {
    pub(crate) fn new(style: FormatStyle) -> Self {
        Self {
            options: style.into(),
            sentence: SentenceOptions::default(),
        }
    }
}

#[allow(dead_code)]
impl<'a> FormatContext<'a> {
    pub(crate) fn with_sentence(
        options: impl Into<FormatOptions>,
        sentence: SentenceOptions<'a>,
    ) -> Self {
        Self {
            options: options.into(),
            sentence,
        }
    }

    pub(crate) fn style(self) -> FormatStyle {
        self.options.style
    }

    pub(crate) fn options(self) -> FormatOptions {
        self.options
    }

    pub(crate) fn sentence(self) -> SentenceOptions<'a> {
        self.sentence
    }

    pub(crate) fn indent_text(self, indent: usize) -> String {
        " ".repeat(self.style().indent_width * indent)
    }

    pub(crate) fn fits_inline(self, indent: usize, text: &str) -> bool {
        !text.contains('\n') && text.chars().count() <= self.max_inline_width(indent)
    }

    fn max_inline_width(self, indent: usize) -> usize {
        self.options
            .style
            .effective_line_width()
            .saturating_sub(self.style().indent_width * indent)
    }
}
