//! Label definitions and reference uses -- the data of the per-file
//! label/reference model: `Vec`-stored records addressed by newtype ids.

use rowan::TextRange;
use smol_str::SmolStr;

/// Index of a [`LabelDef`] in [`SemanticModel::labels`](super::SemanticModel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LabelId(pub(crate) u32);

impl LabelId {
    pub(crate) fn from_index(i: usize) -> Self {
        Self(i as u32)
    }
}

/// Index of a [`LabelRef`] in [`SemanticModel::refs`](super::SemanticModel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RefId(pub(crate) u32);

impl RefId {
    pub(crate) fn from_index(i: usize) -> Self {
        Self(i as u32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelSource {
    Explicit,
    EnvironmentOption,
    ListingOption,
}

/// A label definition site in a `\label{key}` command or a `label=key` option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelDef {
    pub name: SmolStr,
    pub source: LabelSource,
    /// Range of the definition for diagnostics and go-to-definition. For
    /// `\label`, this spans the control word through its key group and excludes
    /// any *second* group the greedy parser may have over-attached (`\label`'s
    /// arity is unknown at parse time; see `builder::label_range`). For an
    /// option, it spans the `label=value` entry.
    pub range: TextRange,
    /// Range of just the trimmed key text (`sec:intro` in either
    /// `\label{sec:intro}` or `label={sec:intro}`). This is the precise span a
    /// rename rewrites -- narrower than [`range`](Self::range), which spans the
    /// whole definition.
    pub key_range: TextRange,
    /// Set by the resolve pass when any reference in this file uses `name`.
    /// This field is per-file only; project consumers consult the cross-file
    /// resolver for namespace-wide references.
    pub referenced: bool,
}

/// Which reference-family command produced a [`LabelRef`]. A small explicit
/// table (the analog of `project::IncludeKind`) kept distinct so later passes
/// can honor differences (`\cref` capitalization, `\nameref` text, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefCommand {
    // Single-key (LaTeX / amsmath / hyperref).
    Ref,
    PageRef,
    EqRef,
    AutoRef,
    NameRef,
    Hyperref,
    // Comma-separated key list (cleveref / varioref).
    Cref,
    CrefUpper,
    Vref,
    VrefUpper,
    CpageRef,
    CpageRefUpper,
    LabelCref,
    LabelCpageRef,
}

impl RefCommand {
    /// Whether this command accepts a comma-separated key list (cleveref /
    /// varioref) rather than a single key.
    pub fn is_key_list(self) -> bool {
        matches!(
            self,
            RefCommand::Cref
                | RefCommand::CrefUpper
                | RefCommand::Vref
                | RefCommand::VrefUpper
                | RefCommand::CpageRef
                | RefCommand::CpageRefUpper
                | RefCommand::LabelCref
                | RefCommand::LabelCpageRef
        )
    }
}

/// A reference *use* site -- one per key. A `\cref{a,b,c}` produces three
/// `LabelRef`s, each carrying the same command kind and command range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelRef {
    pub name: SmolStr,
    pub command: RefCommand,
    /// Range of the enclosing command, shared by all keys split from one
    /// `\cref{a,b,c}` -- used for go-to-def / find-references navigation, which
    /// jumps to the whole command.
    pub range: TextRange,
    /// Range of just this key inside its argument (`b` in `\cref{a,b}`), trimmed of
    /// surrounding whitespace. Unlike [`range`](Self::range), this *is* per-key, so
    /// a rename rewrites exactly one key of a list command.
    pub key_range: TextRange,
    /// Set by the resolve pass when `name` matches a `\label` in *this* file.
    pub resolved: bool,
}

/// Which definer command produced a [`GlossaryDef`]. Kept distinct so a later
/// hover/goto-def pass can render the entry appropriately (an acronym has
/// short/long groups; an entry has a key=value settings group).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlossaryDefKind {
    /// `\newglossaryentry` / `\longnewglossaryentry`.
    Entry,
    /// `\newacronym` (glossaries).
    Acronym,
    /// `\newabbreviation` (glossaries-extra).
    Abbreviation,
}

/// A glossary/acronym key definition site (`\newglossaryentry{key}{...}`,
/// `\newacronym[opts]{key}{short}{long}`, ...). The definition-side analog of
/// [`LabelDef`]; the reference side (`\gls{key}`) is classified directly off the
/// CST by completion and carries no stored model record yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlossaryDef {
    /// The entry key, as authored.
    pub key: SmolStr,
    pub kind: GlossaryDefKind,
    /// Range of the command through its key group (like [`LabelDef::range`])--
    /// the navigation target for a future go-to-definition.
    pub range: TextRange,
    /// Range of just the trimmed key text inside the braces -- the precise span a
    /// future rename would rewrite.
    pub key_range: TextRange,
}

/// Which definer command produced a [`ColorDef`]. Kept distinct so a later
/// hover/goto-def pass can render the definition appropriately (`\definecolor`
/// carries a model + spec; `\colorlet` aliases an existing color).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorDefKind {
    /// `\definecolor{name}{model}{spec}`.
    DefineColor,
    /// `\providecolor{name}{model}{spec}`.
    ProvideColor,
    /// `\colorlet{name}{base}`.
    Colorlet,
}

/// A color-name definition site (`\definecolor{name}{model}{spec}`,
/// `\colorlet{name}{base}`, ...). The definition-side analog of [`LabelDef`],
/// collected so color-name completion can offer document-defined colors
/// alongside the built-in list; the reference side (`\textcolor{name}{...}`) is
/// classified directly off the CST by completion and carries no stored record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorDef {
    /// The color name, as authored (the first `{...}` group).
    pub name: SmolStr,
    pub kind: ColorDefKind,
    /// Range of the command through its name group (like [`LabelDef::range`])--
    /// the navigation target for a future go-to-definition.
    pub range: TextRange,
    /// Range of just the trimmed name text inside the braces -- the precise span a
    /// future rename would rewrite.
    pub key_range: TextRange,
}

/// A citation *use* site -- one per key. A `\cite{a,b}` produces two
/// `CitationRef`s. Citations are always cross-file: cite keys live in `.bib`
/// files, so there is no in-file resolution (no `resolved` flag); the
/// `undefined-citation` lint resolves them against the project's bibliography via
/// `project::citations::ResolvedCitations` (in the `badness` crate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CitationRef {
    /// The cite key, as authored.
    pub name: SmolStr,
    /// The citation command that introduced it, sans backslash (`cite`,
    /// `parencite`, `nocite`, ...) -- informational, for diagnostics.
    pub command: SmolStr,
    /// Range of the enclosing command (shared by keys split from one `\cite{a,b}`,
    /// like [`LabelRef::range`]).
    pub range: TextRange,
    /// Range of just this key inside the braces (`b` in `\cite{a,b}`), trimmed of
    /// surrounding whitespace -- the precise span a rename rewrites.
    pub key_range: TextRange,
}
