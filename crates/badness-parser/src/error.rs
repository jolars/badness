use std::ops::Range;

/// A syntax error, carried on a side channel keyed by byte range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub(crate) message: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl SyntaxError {
    /// Human-readable diagnostic text. The wording may change between releases.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The half-open range in UTF-8 bytes from the start of the source.
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    /// Take ownership of the diagnostic text and its source range.
    pub fn into_parts(self) -> (String, Range<usize>) {
        (self.message, self.start..self.end)
    }
}
