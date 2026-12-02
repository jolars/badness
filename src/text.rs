//! Live document buffers and conversion between byte offsets and positions.

pub mod buffer;
pub mod line_index;

pub use buffer::TextBuffer;
pub use line_index::{LineCol, LineIndex, LineTable, PositionEncoding};
