//! Badness is a formatter, linter, and language server for LaTeX, built
//! on a lossless rowan CST.

pub mod ast;
pub mod bib;
pub mod cli;
pub mod completion;
pub mod config;
pub mod declarations;
pub mod directives;
pub mod file_discovery;
pub mod formatter;
pub mod incremental;
pub mod ipc;
pub mod linter;
pub mod lsp;
pub mod parser;
pub mod project;
pub mod semantic;
pub mod syntax;
pub mod text;
