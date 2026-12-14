//! Load and resolve `badness.toml` for the CLI and language server. Library
//! callers pass resolved settings to the formatter and linter.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::declarations::{
    CommandDecl, CommandDecls, DeclarationError, Declarations, EnvironmentDecl, EnvironmentDecls,
    ResolvedDeclarations,
};
use crate::formatter::{
    CodeWrap, FormatOptions, FormatStyle, ItemIndent, LineEnding, MathWrap, WrapMode,
};
use crate::width::{MAX_WIDTH, MIN_INDENT_WIDTH, MIN_LINE_WIDTH};

pub const CONFIG_FILE_NAME: &str = "badness.toml";

/// Environment variable naming a config file to use when no project
/// `badness.toml` is discovered. Sits between project discovery and the
/// global user config in [`Config::resolve`]'s
/// precedence, and shadows the global file entirely when set.
pub const CONFIG_ENV_VAR: &str = "BADNESS_CONFIG";

const DEFAULT_LINE_WIDTH: u32 = 80;
const DEFAULT_INDENT_WIDTH: u32 = 2;

/// Built-in exclude patterns applied when `exclude` is unset (a present `exclude`
/// replaces them). Discovery already skips unsupported file kinds.
/// `extend-exclude` is always layered on top of whichever base is in effect.
pub const DEFAULT_EXCLUDE: &[&str] = &[".git/"];

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    /// Path to a config file whose settings this file inherits. Relative paths
    /// are resolved from the directory containing the file that declares them.
    /// Chains are allowed; values in this file override inherited values.
    #[serde(default)]
    pub extend: Option<String>,
    /// Gitignore-style patterns for both formatting and lint discovery. Paths
    /// are relative to the directory containing this configuration file.
    ///
    /// This list replaces the built-in exclusions when present.
    /// [`extend_exclude`](Self::extend_exclude) adds patterns in either case.
    #[serde(default)]
    pub exclude: Option<Vec<String>>,
    /// Gitignore-style patterns added *in addition to* whichever base set
    /// [`exclude`](Self::exclude) selects (Ruff's `extend-exclude` semantics). Use
    /// this to skip a few extra paths without restating the defaults.
    #[serde(default)]
    pub extend_exclude: Vec<String>,
    /// Formatter settings from the `[format]` section.
    #[serde(default)]
    pub format: FormatConfig,
    /// Linter rule selection from the `[lint]` section.
    #[serde(default)]
    pub lint: LintConfig,
    /// Build-artifact locations from the `[build]` section.
    #[serde(default)]
    pub build: BuildConfig,
    /// Project-defined reference and citation command families. Unlike
    /// environment declarations, these affect semantic analysis only.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, CommandDecl>")]
    pub commands: CommandDecls,
    /// Declare the behavior and delimiter spellings of custom environments.
    /// Badness shares this declaration format with the dprint plugin so both
    /// front ends give the parser the same data.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, EnvironmentDecl>")]
    pub environments: EnvironmentDecls,
}

impl Config {
    /// The final, ordered exclude pattern list: the base set (configured
    /// `exclude`, or [`DEFAULT_EXCLUDE`] when unset) followed by `extend-exclude`.
    /// `extra` (the CLI `--exclude` patterns) is appended last so command-line
    /// excludes always layer on top. The
    /// [`ExcludeFilter`](crate::file_discovery::ExcludeFilter) compiles this list.
    pub fn exclude_patterns(&self, extra: &[String]) -> Vec<String> {
        let mut patterns: Vec<String> = match &self.exclude {
            Some(patterns) => patterns.clone(),
            None => DEFAULT_EXCLUDE.iter().map(|p| p.to_string()).collect(),
        };
        patterns.extend(self.extend_exclude.iter().cloned());
        patterns.extend(extra.iter().cloned());
        patterns
    }

    /// Collect the declaration maps as one value so the parser and signature
    /// database can consume them directly.
    pub fn declarations(&self) -> Declarations {
        Declarations {
            commands: self.commands.clone(),
            environments: self.environments.clone(),
        }
    }

    /// Resolve declarations for the parser and signature database. Config
    /// loading validates them first, but callers that construct a config
    /// directly may supply invalid entries. Fall back to an empty set then.
    pub fn resolved_declarations(&self) -> ResolvedDeclarations {
        self.declarations().resolve().unwrap_or_default()
    }
}

/// The `[format]` section of `badness.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct FormatConfig {
    /// Width used for layout decisions; zero disables width-based wrapping.
    #[serde(default)]
    #[schemars(
        with = "u32",
        default = "default_line_width",
        range(min = MIN_LINE_WIDTH, max = MAX_WIDTH)
    )]
    pub line_width: Option<u32>,
    #[serde(default)]
    #[schemars(
        with = "u32",
        default = "default_indent_width",
        range(min = MIN_INDENT_WIDTH, max = MAX_WIDTH)
    )]
    pub indent_width: Option<u32>,
    /// How continuation lines in list items are indented from the `\item`
    /// column. See [`ItemIndentConfig`].
    #[serde(default)]
    pub item_indent: ItemIndentConfig,
    /// Wrapping preset for prose, code, and display math. Defaults to `reflow`.
    /// Individual domains can override the preset.
    #[serde(default)]
    pub wrap: Option<WrapModeConfig>,
    /// Overrides for prose paragraphs and prose arguments.
    pub prose: Option<DomainFormatConfig<WrapModeConfig>>,
    /// Overrides for LaTeX code constructs.
    pub code: Option<DomainFormatConfig<CodeWrapConfig>>,
    /// Overrides for display math.
    pub math: Option<DomainFormatConfig<DisplayWrapConfig>>,
    /// Compatibility alias for `format.math.wrap`. Use `reflow` in the math
    /// table for the legacy value `break`.
    #[serde(default)]
    pub math_wrap: Option<MathWrapConfig>,
    /// How formatted line breaks are spelled. See [`LineEndingConfig`]. When
    /// omitted (or `auto`), each file keeps the endings it was written with.
    #[serde(default)]
    pub line_ending: Option<LineEndingConfig>,
    /// Exact LaTeX environment names whose source layout the formatter preserves.
    #[serde(default)]
    pub skip_environments: Vec<String>,
    /// Document language (a BCP-47-style code, e.g. `en`, `de`, `pt-BR`), used by
    /// the sentence-based wrap modes to pick the sentence-boundary
    /// abbreviation profile. Unknown or absent languages fall back to English.
    /// (Auto-detection from babel/polyglossia is not yet implemented.)
    #[serde(default)]
    pub lang: Option<String>,
    /// User-supplied no-break abbreviations for sentence-based wrap modes,
    /// keyed by language code or the literal `default` bucket (applied to
    /// every document). An abbreviation here never ends a sentence, so a line is
    /// not broken after it. Merged on top of the built-in per-language lists.
    #[serde(default)]
    pub no_break_abbreviations: BTreeMap<String, Vec<String>>,
}

/// Wrap and width overrides for one formatting domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct DomainFormatConfig<W> {
    /// Override this domain's wrap policy.
    pub wrap: Option<W>,
    /// Override the shared line width. Zero disables width-based wrapping.
    #[schemars(with = "Option<u32>", range(min = MIN_LINE_WIDTH, max = MAX_WIDTH))]
    pub line_width: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CodeWrapConfig {
    Reflow,
    Preserve,
}

impl From<CodeWrapConfig> for CodeWrap {
    fn from(value: CodeWrapConfig) -> Self {
        match value {
            CodeWrapConfig::Reflow => Self::Reflow,
            CodeWrapConfig::Preserve => Self::Preserve,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayWrapConfig {
    /// Use the math policy of the shared wrapping preset.
    Auto,
    /// Break long formulas at top-level relations and binary operators.
    Reflow,
    /// Keep authored line breaks in the formula.
    Preserve,
    /// Keep the formula on one line regardless of width.
    SingleLine,
}

impl From<DisplayWrapConfig> for MathWrap {
    fn from(value: DisplayWrapConfig) -> Self {
        match value {
            DisplayWrapConfig::Auto => Self::Auto,
            DisplayWrapConfig::Reflow => Self::Break,
            DisplayWrapConfig::Preserve => Self::Preserve,
            DisplayWrapConfig::SingleLine => Self::SingleLine,
        }
    }
}

/// The `item-indent` key under `[format]`. A serde-named mirror of
/// [`ItemIndent`], the same split as [`WrapModeConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ItemIndentConfig {
    /// Align continuations under the body following a bare `\item `.
    #[default]
    Hang,
    /// Indent continuations by one `indent-width` step.
    Indent,
    /// Align continuations with the `\item` command.
    None,
}

impl From<ItemIndentConfig> for ItemIndent {
    fn from(value: ItemIndentConfig) -> Self {
        match value {
            ItemIndentConfig::Hang => ItemIndent::Hang,
            ItemIndentConfig::Indent => ItemIndent::Indent,
            ItemIndentConfig::None => ItemIndent::None,
        }
    }
}

/// Keep the TOML spellings for `[format].wrap` separate from the
/// formatter's [`WrapMode`] API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum WrapModeConfig {
    /// Greedy fill: wrap words to the line width.
    Reflow,
    /// Prefer acceptable authored breaks, changing the smallest possible region
    /// (revision-stable wrapping).
    Stable,
    /// Put each sentence on one line, regardless of width.
    Sentence,
    /// Start each sentence on a new line and wrap long sentences to the line width.
    SentenceWrap,
    /// Keep authored breaks and add sentence breaks, regardless of width.
    Semantic,
    /// Keep authored and sentence breaks, and wrap overlong lines to the line width.
    SemanticWrap,
    /// Leave authored line breaks untouched.
    Preserve,
}

impl From<WrapModeConfig> for WrapMode {
    fn from(value: WrapModeConfig) -> Self {
        match value {
            WrapModeConfig::Reflow => WrapMode::Reflow,
            WrapModeConfig::Stable => WrapMode::Stable,
            WrapModeConfig::Sentence => WrapMode::Sentence,
            WrapModeConfig::SentenceWrap => WrapMode::SentenceWrap,
            WrapModeConfig::Semantic => WrapMode::Semantic,
            WrapModeConfig::SemanticWrap => WrapMode::SemanticWrap,
            WrapModeConfig::Preserve => WrapMode::Preserve,
        }
    }
}

/// The `math-wrap` key under `[format]`. A serde-named mirror of [`MathWrap`],
/// the same split as [`WrapModeConfig`]. Scope: single-formula display math
/// (`\[...\]`, `$$...$$`, a non-grid `equation`); grid environments and inline
/// `$...$` are unaffected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MathWrapConfig {
    /// Derive from the effective `wrap`: `preserve` -> `preserve`, else `break`.
    Auto,
    /// Keep authored line breaks inside the body (in-line spacing still
    /// normalized).
    Preserve,
    /// Never insert breaks; a long body overflows the line width.
    SingleLine,
    /// Break a too-long body before its top-level operators (amsmath style).
    Break,
}

impl From<MathWrapConfig> for MathWrap {
    fn from(value: MathWrapConfig) -> Self {
        match value {
            MathWrapConfig::Auto => MathWrap::Auto,
            MathWrapConfig::Preserve => MathWrap::Preserve,
            MathWrapConfig::SingleLine => MathWrap::SingleLine,
            MathWrapConfig::Break => MathWrap::Break,
        }
    }
}

impl MathWrapConfig {
    fn canonical_name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Preserve => "preserve",
            Self::SingleLine => "single-line",
            Self::Break => "reflow",
        }
    }
}

/// The `line-ending` key under `[format]`. A serde-named mirror of
/// [`LineEnding`], the same split as [`WrapModeConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LineEndingConfig {
    /// Keep whatever the file was written with (CRLF if its first line break is
    /// one, LF otherwise).
    Auto,
    /// Always `\n`.
    Lf,
    /// Always `\r\n`.
    Crlf,
    /// The platform's convention: `\r\n` on Windows, `\n` elsewhere.
    Native,
}

impl From<LineEndingConfig> for LineEnding {
    fn from(value: LineEndingConfig) -> Self {
        match value {
            LineEndingConfig::Auto => LineEnding::Auto,
            LineEndingConfig::Lf => LineEnding::Lf,
            LineEndingConfig::Crlf => LineEnding::Crlf,
            LineEndingConfig::Native => LineEnding::Native,
        }
    }
}

impl FormatConfig {
    /// Validate values, returning a [`ConfigError::InvalidValue`] with the
    /// originating file path (when known) for diagnostics.
    pub fn validate(&self, path: Option<&Path>) -> Result<(), ConfigError> {
        if let Some(width) = self.line_width {
            validate_width("line-width", width, MIN_LINE_WIDTH, path)?;
        }
        for (field, width) in [
            (
                "prose.line-width",
                self.prose.and_then(|domain| domain.line_width),
            ),
            (
                "code.line-width",
                self.code.and_then(|domain| domain.line_width),
            ),
            (
                "math.line-width",
                self.math.and_then(|domain| domain.line_width),
            ),
        ] {
            if let Some(width) = width {
                validate_width(field, width, MIN_LINE_WIDTH, path)?;
            }
        }
        if let Some(width) = self.indent_width {
            validate_width("indent-width", width, MIN_INDENT_WIDTH, path)?;
        }
        Ok(())
    }
}

fn default_line_width() -> u32 {
    DEFAULT_LINE_WIDTH
}

fn default_indent_width() -> u32 {
    DEFAULT_INDENT_WIDTH
}

/// TeX build artifact locations used by the language server for label
/// numbers, document symbols, and forward search.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct BuildConfig {
    /// Directory holding the build's `.aux` files (latexmk's `-auxdir`/`-outdir`),
    /// resolved relative to the root document's directory when not absolute. When
    /// unset, each document's `.aux` is expected next to it (plain
    /// `latex`/`pdflatex` runs).
    #[serde(default)]
    pub aux_dir: Option<PathBuf>,
    /// Directory holding the build's PDF output (latexmk's `-outdir`), resolved
    /// relative to the root document's directory when not absolute. When unset,
    /// the PDF is expected next to the root document. Read by forward search.
    #[serde(default)]
    pub pdf_dir: Option<PathBuf>,
    /// The compiled PDF's file name, when the build does not name it after the
    /// root document (latexmk's `-jobname`). A bare file name resolved inside
    /// [`pdf_dir`](Self::pdf_dir), never a path; `.pdf` is appended when it
    /// carries no extension.
    #[serde(default)]
    pub pdf_filename: Option<String>,
    /// Root document compiled by the TeX engine. Relative paths resolve from
    /// the directory containing `badness.toml`.
    ///
    /// Set this when the root is outside the files visible to the language
    /// server, such as when opening a chapter by itself.
    #[serde(default)]
    pub root: Option<PathBuf>,
}

impl BuildConfig {
    fn validate(&self, path: Option<&Path>) -> Result<(), ConfigError> {
        // A directory here would be silently ignored (the name is joined onto
        // `pdf-dir`), so reject it rather than resolve a PDF the user did not
        // mean.
        if let Some(name) = &self.pdf_filename
            && Path::new(name).components().count() != 1
        {
            return Err(ConfigError::InvalidValue {
                path: path.map(Path::to_path_buf),
                field: "pdf-filename",
                message: format!(
                    "must be a bare file name; use `pdf-dir` for the directory, got `{name}`"
                ),
            });
        }
        Ok(())
    }
}

/// The `[lint]` section of `badness.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct LintConfig {
    /// Base rule IDs to enable. When `None`, default-enabled rules run.
    /// Unknown rule IDs are reported at lint-time, not at config parse-time.
    #[serde(default)]
    pub select: Option<Vec<String>>,
    /// Additional rule IDs to enable alongside `select` or the defaults.
    #[serde(default)]
    pub extend_select: Vec<String>,
    /// Rule IDs to disable, including those in `extend-select`.
    #[serde(default)]
    pub ignore: Vec<String>,
}

impl FormatConfig {
    pub fn format_options(&self) -> FormatOptions {
        let mut style = FormatStyle::from(self);
        style.wrap = self.wrap.map_or_else(WrapMode::default, Into::into);
        let mut options = FormatOptions::from(style);
        options.set_wrap_preset(style.wrap);
        options.prose_wrap = self.prose.and_then(|domain| domain.wrap).map(Into::into);
        if let Some(wrap) = self.code.and_then(|domain| domain.wrap) {
            options.code_wrap = Some(wrap.into());
        }
        options.prose_line_width = self
            .prose
            .and_then(|domain| domain.line_width)
            .map(|w| w as usize);
        options.code_line_width = self
            .code
            .and_then(|domain| domain.line_width)
            .map(|w| w as usize);
        options.math_line_width = self
            .math
            .and_then(|domain| domain.line_width)
            .map(|w| w as usize);
        options
    }
}

/// Warn about a width that the selected prose policy ignores.
pub(crate) fn prose_line_width_warning(options: FormatOptions) -> Option<String> {
    options.prose_line_width.filter(|&width| width > 0)?;
    let (mode, wrapped) = match options.prose_wrap.unwrap_or(options.style.wrap) {
        WrapMode::Sentence => ("sentence", "sentence-wrap"),
        WrapMode::Semantic => ("semantic", "semantic-wrap"),
        _ => return None,
    };
    Some(format!(
        "`format.prose.line-width` has no effect on prose wrapping with `wrap = \"{mode}\"`. Use `wrap = \"{wrapped}\"` to wrap long lines."
    ))
}

impl From<&FormatConfig> for FormatStyle {
    /// Leave paragraph wrap at its default here. Callers apply the effective
    /// setting after combining config and command-line or editor overrides.
    fn from(config: &FormatConfig) -> Self {
        let math_wrap = config
            .math
            .and_then(|domain| domain.wrap)
            .map(MathWrap::from)
            .or_else(|| config.math_wrap.map(MathWrap::from))
            .unwrap_or_default();
        FormatStyle::default()
            .with_line_width(config.line_width.unwrap_or(DEFAULT_LINE_WIDTH) as usize)
            .with_indent_width(config.indent_width.unwrap_or(DEFAULT_INDENT_WIDTH) as usize)
            .with_item_indent(config.item_indent.into())
            .with_math_wrap(math_wrap)
            .with_line_ending(config.line_ending.map_or(LineEnding::Auto, Into::into))
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse {
        path: PathBuf,
        line: usize,
        column: usize,
        message: String,
    },
    InvalidValue {
        path: Option<PathBuf>,
        field: &'static str,
        message: String,
    },
    /// A declaration broke one of its rules. Separate from
    /// [`InvalidValue`](Self::InvalidValue) because the offending key is
    /// dynamic (`environments.myenv.like`, not a fixed field name) and the
    /// explanation is the parser crate's to give.
    Declaration {
        path: Option<PathBuf>,
        source: DeclarationError,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "failed to read {}: {source}", path.display())
            }
            Self::Parse {
                path,
                line,
                column,
                message,
            } => write!(f, "{}:{line}:{column}: {message}", path.display()),
            Self::InvalidValue {
                path,
                field,
                message,
            } => match path {
                Some(path) => write!(f, "{}: invalid `{field}`: {message}", path.display()),
                None => write!(f, "invalid `{field}`: {message}"),
            },
            Self::Declaration { path, source } => match path {
                Some(path) => write!(f, "{}: {source}", path.display()),
                None => write!(f, "{source}"),
            },
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Declaration { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl Config {
    /// Parse a `badness.toml` from disk and validate it.
    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        Self::load_from_with_paths(path).map(|(config, _)| config)
    }

    /// Load a config and return the files that contributed to it, leaf first.
    /// The language server uses these paths to invalidate cached settings.
    pub fn load_from_with_paths(path: &Path) -> Result<(Self, Vec<PathBuf>), ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let table = parse_table(&text, path)?;
        let mut chain = vec![path.to_path_buf()];
        if !table.contains_key("extend") {
            return Ok((Self::parse_str(&text, path)?, chain));
        }
        let merged = merge_extended(table, path, &mut chain)?;
        let text = toml::to_string(&merged).expect("a parsed TOML table can be serialized");
        Ok((Self::parse_str(&text, path)?, chain))
    }

    fn parse_str(text: &str, path: &Path) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|err| {
            let (line, column) = match err.span() {
                Some(span) => byte_offset_to_line_col(text, span.start),
                None => (1, 1),
            };
            ConfigError::Parse {
                path: path.to_path_buf(),
                line,
                column,
                message: err.message().to_string(),
            }
        })?;
        config.validate(Some(path))?;
        Ok(config)
    }

    fn validate(&self, path: Option<&Path>) -> Result<(), ConfigError> {
        self.format.validate(path)?;
        self.build.validate(path)?;
        // Resolve at load time so invalid declarations produce a config error.
        self.declarations()
            .resolve()
            .map(|_| ())
            .map_err(|source| ConfigError::Declaration {
                path: path.map(Path::to_path_buf),
                source,
            })
    }

    /// Walk `start` and its ancestors looking for a `badness.toml`. Stops at the
    /// first match or at a directory that contains a `.git` entry (repo root),
    /// whichever comes first. Returns `None` if neither is found before the
    /// filesystem root. The global user config is *not* consulted here; that
    /// fallback lives in [`resolve`](Self::resolve).
    pub fn discover(start: &Path) -> Result<Option<(PathBuf, Self)>, ConfigError> {
        Self::discover_path(start)?
            .map(|path| Self::load_from(&path).map(|config| (path, config)))
            .transpose()
    }

    fn discover_path(start: &Path) -> Result<Option<PathBuf>, ConfigError> {
        let canonical = start.canonicalize().map_err(|source| ConfigError::Io {
            path: start.to_path_buf(),
            source,
        })?;
        for dir in canonical.ancestors() {
            let candidate = dir.join(CONFIG_FILE_NAME);
            if candidate.is_file() {
                return Ok(Some(candidate));
            }
            if dir.join(".git").exists() {
                break;
            }
        }
        Ok(None)
    }

    /// Config resolution for the CLI and the language server. Precedence:
    /// an explicit `--config` path, then a discovered project `badness.toml`,
    /// then a file named by [`$BADNESS_CONFIG`](CONFIG_ENV_VAR), then the
    /// global user config, then built-in defaults.
    /// Whole-file fallback, never a merge. `no_config` skips every file
    /// (project, env, and global). CLI flag overrides for the formatter/lint
    /// knobs are applied by the caller after this returns.
    pub fn resolve(
        explicit: Option<&Path>,
        no_config: bool,
        anchor: &Path,
    ) -> Result<(Self, ConfigSource), ConfigError> {
        Self::resolve_with_paths(explicit, no_config, anchor)
            .map(|(config, source, _)| (config, source))
    }

    /// Resolve configuration and return every file in its `extend` chain.
    pub fn resolve_with_paths(
        explicit: Option<&Path>,
        no_config: bool,
        anchor: &Path,
    ) -> Result<(Self, ConfigSource, Vec<PathBuf>), ConfigError> {
        ConfigSource::for_directory(explicit, no_config, anchor)?.load_with_paths()
    }

    /// [`resolve`](Self::resolve) with the env and global fallback paths
    /// injected, so tests can exercise them without touching the real
    /// environment or home directory.
    #[cfg(test)]
    fn resolve_with_fallbacks(
        explicit: Option<&Path>,
        no_config: bool,
        anchor: &Path,
        env: Option<&Path>,
        global: Option<&Path>,
    ) -> Result<(Self, ConfigSource), ConfigError> {
        Self::resolve_with_fallbacks_and_paths(explicit, no_config, anchor, env, global)
            .map(|(config, source, _)| (config, source))
    }

    #[cfg(test)]
    fn resolve_with_fallbacks_and_paths(
        explicit: Option<&Path>,
        no_config: bool,
        anchor: &Path,
        env: Option<&Path>,
        global: Option<&Path>,
    ) -> Result<(Self, ConfigSource, Vec<PathBuf>), ConfigError> {
        ConfigSource::select(explicit, no_config, anchor, env, global)?.load_with_paths()
    }
}

fn parse_table(text: &str, path: &Path) -> Result<toml::Table, ConfigError> {
    toml::from_str(text).map_err(|err: toml::de::Error| {
        let (line, column) = err
            .span()
            .map(|span| byte_offset_to_line_col(text, span.start))
            .unwrap_or((1, 1));
        ConfigError::Parse {
            path: path.to_path_buf(),
            line,
            column,
            message: err.message().to_owned(),
        }
    })
}

fn canonical_config_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn merge_extended(
    mut child: toml::Table,
    path: &Path,
    chain: &mut Vec<PathBuf>,
) -> Result<toml::Table, ConfigError> {
    normalize_math_wrap(&mut child, path)?;
    let Some(extend) = child.get("extend") else {
        return Ok(child);
    };
    let extend = extend.as_str().ok_or_else(|| ConfigError::InvalidValue {
        path: Some(path.to_path_buf()),
        field: "extend",
        message: "must be a string path".to_owned(),
    })?;
    let base = extend_path(extend, path);
    let canonical = canonical_config_path(&base);
    if chain
        .iter()
        .any(|existing| canonical_config_path(existing) == canonical)
    {
        return Err(ConfigError::InvalidValue {
            path: Some(path.to_path_buf()),
            field: "extend",
            message: format!("configuration cycle: {}", canonical.display()),
        });
    }
    chain.push(base.clone());
    let text = fs::read_to_string(&base).map_err(|source| ConfigError::Io {
        path: base.clone(),
        source,
    })?;
    let parent = merge_extended(parse_table(&text, &base)?, &base, chain)?;
    merge_config_tables(&mut child, parent);
    Ok(child)
}

/// Merge both spellings as a single setting. An explicit `math.wrap` in the
/// same file takes precedence over the alias.
fn normalize_math_wrap(table: &mut toml::Table, path: &Path) -> Result<(), ConfigError> {
    let Some(format) = table.get_mut("format").and_then(toml::Value::as_table_mut) else {
        return Ok(());
    };
    let Some(alias) = format.remove("math-wrap") else {
        return Ok(());
    };
    let wrap = alias
        .try_into::<MathWrapConfig>()
        .map_err(|error| ConfigError::InvalidValue {
            path: Some(path.to_path_buf()),
            field: "format.math-wrap",
            message: error.message().to_owned(),
        })?;
    let math = format
        .entry("math")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    if let Some(math) = math.as_table_mut() {
        math.entry("wrap")
            .or_insert_with(|| toml::Value::String(wrap.canonical_name().to_owned()));
    }
    Ok(())
}

fn extend_path(extend: &str, path: &Path) -> PathBuf {
    let expanded = if let Some(home) = dirs::home_dir() {
        if extend == "~" {
            home
        } else if let Some(rest) = extend.strip_prefix("~/") {
            home.join(rest)
        } else {
            PathBuf::from(extend)
        }
    } else {
        PathBuf::from(extend)
    };
    if expanded.is_absolute() {
        expanded
    } else {
        path.parent()
            .unwrap_or_else(|| Path::new("."))
            .join(expanded)
    }
}

/// Fill keys absent from the child, recursively preserving sibling settings.
/// `extend-exclude` and `extend-select` accumulate across files; other arrays replace.
fn merge_config_tables(child: &mut toml::Table, parent: toml::Table) {
    for (key, inherited) in parent {
        match child.get_mut(&key) {
            None => {
                child.insert(key, inherited);
            }
            Some(current)
                if matches!(key.as_str(), "extend-exclude" | "extend-select")
                    && current.is_array()
                    && inherited.is_array() =>
            {
                let mut combined = inherited.as_array().expect("checked array").clone();
                combined.extend(current.as_array().expect("checked array").iter().cloned());
                *current = toml::Value::Array(combined);
            }
            Some(toml::Value::Table(current)) if inherited.is_table() => {
                merge_config_tables(
                    current,
                    inherited.as_table().expect("checked table").clone(),
                );
            }
            Some(_) => {}
        }
    }
}

/// Which configuration source [`Config::resolve`] loaded, carrying its path.
///
/// The distinction matters for relative exclude patterns: a project-local file
/// anchors them at its own directory, while the global config has no project
/// location and anchors at the caller's directory instead (see
/// [`exclude_root`](Self::exclude_root)).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConfigSource {
    /// Loaded from an explicit `--config <path>`.
    Explicit(PathBuf),
    /// Discovered by the ancestor walk from the input's directory.
    Discovered(PathBuf),
    /// Named by the [`$BADNESS_CONFIG`](CONFIG_ENV_VAR) environment variable,
    /// used when no project config is discovered.
    Env(PathBuf),
    /// The global user config (e.g. `~/.config/badness/config.toml`), used when
    /// no project config is discovered and `$BADNESS_CONFIG` is unset.
    Global(PathBuf),
    /// No config file found; built-in defaults are in use.
    None,
}

impl ConfigSource {
    pub(crate) fn for_directory(
        explicit: Option<&Path>,
        no_config: bool,
        directory: &Path,
    ) -> Result<Self, ConfigError> {
        Self::select(
            explicit,
            no_config,
            directory,
            env_config_path().as_deref(),
            global_config_path().as_deref(),
        )
    }

    fn select(
        explicit: Option<&Path>,
        no_config: bool,
        directory: &Path,
        env: Option<&Path>,
        global: Option<&Path>,
    ) -> Result<Self, ConfigError> {
        if no_config {
            return Ok(Self::None);
        }
        if let Some(path) = explicit {
            return Ok(Self::Explicit(path.to_path_buf()));
        }
        if let Some(path) = Config::discover_path(directory)? {
            return Ok(Self::Discovered(path));
        }
        // Select the fallback before loading it so a broken file is reported.
        if let Some(path) = env {
            return Ok(Self::Env(path.to_path_buf()));
        }
        Ok(global.map_or(Self::None, |path| Self::Global(path.to_path_buf())))
    }

    fn load_with_paths(self) -> Result<(Config, Self, Vec<PathBuf>), ConfigError> {
        let (config, paths) = match self.path() {
            Some(path) => Config::load_from_with_paths(path)?,
            None => (Config::default(), Vec::new()),
        };
        Ok((config, self, paths))
    }

    /// Path of the resolved config file, if any.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Explicit(p) | Self::Discovered(p) | Self::Env(p) | Self::Global(p) => Some(p),
            Self::None => None,
        }
    }

    /// The directory relative exclude patterns resolve against: the config
    /// file's own directory for a project-local file, or `anchor` (the CLI
    /// working directory, or the document's directory in the LSP) for the
    /// env and global configs and the no-config case, which have no project
    /// location.
    pub fn exclude_root<'a>(&'a self, anchor: &'a Path) -> &'a Path {
        match self {
            Self::Explicit(p) | Self::Discovered(p) => p.parent().unwrap_or(anchor),
            Self::Env(_) | Self::Global(_) | Self::None => anchor,
        }
    }
}

/// Path named by the [`$BADNESS_CONFIG`](CONFIG_ENV_VAR) environment variable,
/// or `None` when unset or empty (an empty value counts as unset, the usual
/// shell convention).
fn env_config_path() -> Option<PathBuf> {
    let value = std::env::var_os(CONFIG_ENV_VAR)?;
    if value.is_empty() {
        return None;
    }
    Some(PathBuf::from(value))
}

/// Path to the global user config, the fallback when no project `badness.toml`
/// is discovered: the first existing file among
/// `$XDG_CONFIG_HOME/badness/config.toml`, `~/.config/badness/config.toml`, and
/// `<platform config dir>/badness/config.toml` (Windows `%APPDATA%`, macOS
/// `~/Library/Application Support`). The `~/.config` candidate is checked on
/// every platform so the CLI-dotfile convention works on macOS and Windows too.
fn global_config_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        candidates.push(PathBuf::from(xdg));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".config"));
    }
    if let Some(config) = dirs::config_dir() {
        candidates.push(config);
    }
    candidates
        .into_iter()
        .map(|dir| dir.join("badness").join("config.toml"))
        .find(|path| path.is_file())
}

fn validate_width(
    field: &'static str,
    value: u32,
    min: u32,
    path: Option<&Path>,
) -> Result<(), ConfigError> {
    if !(min..=MAX_WIDTH).contains(&value) {
        return Err(ConfigError::InvalidValue {
            path: path.map(Path::to_path_buf),
            field,
            message: format!("must be between {min} and {MAX_WIDTH}, got {value}"),
        });
    }
    Ok(())
}

fn byte_offset_to_line_col(source: &str, offset: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut column = 1usize;
    let clamped = offset.min(source.len());
    for ch in source[..clamped].chars() {
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn parse(text: &str) -> Result<Config, ConfigError> {
        Config::parse_str(text, Path::new("badness.toml"))
    }

    #[test]
    fn extend_merges_sections_and_declarations() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base.toml");
        fs::write(&base, "exclude = ['base/']\nextend-exclude = ['one/']\n[format]\nline-width = 60\nwrap = 'preserve'\n[lint]\nselect = ['duplicate-label']\n[commands.refs]\nlike = 'cref'\n[environments.myenv]\nlike = 'align'\n").unwrap();
        let child_dir = dir.path().join("project");
        fs::create_dir(&child_dir).unwrap();
        let child = child_dir.join("badness.toml");
        fs::write(&child, "extend = '../base.toml'\nexclude = ['child/']\nextend-exclude = ['two/']\n[format]\nline-width = 90\n[lint]\nignore = ['duplicate-label']\n[commands.refs]\nlike = 'Cref'\n[environments.myenv]\nbegin = ['\\bea']\n").unwrap();

        let config = Config::load_from(&child).unwrap();
        assert_eq!(
            config.exclude.as_deref(),
            Some(["child/".to_owned()].as_slice())
        );
        assert_eq!(config.extend_exclude, ["one/", "two/"]);
        assert_eq!(config.format.line_width, Some(90));
        assert_eq!(config.format.wrap, Some(WrapModeConfig::Preserve));
        assert_eq!(config.lint.select, Some(vec!["duplicate-label".to_owned()]));
        assert_eq!(config.lint.ignore, ["duplicate-label"]);
        assert_eq!(config.commands["refs"].like.as_deref(), Some("Cref"));
        assert_eq!(config.environments["myenv"].like.as_deref(), Some("align"));
        assert_eq!(config.environments["myenv"].begin[0].as_str(), "bea");
    }

    #[test]
    fn extend_merges_math_wrap_aliases_as_one_setting() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("base.toml");
        let child = dir.path().join("badness.toml");
        for (parent_settings, child_settings, expected) in [
            (
                "[format.math]\nwrap = 'preserve'\nline-width = 120\n",
                "[format]\nmath-wrap = 'break'\n",
                MathWrap::Break,
            ),
            (
                "[format]\nmath-wrap = 'break'\n[format.math]\nline-width = 120\n",
                "[format.math]\nwrap = 'preserve'\n",
                MathWrap::Preserve,
            ),
            (
                "[format]\nmath-wrap = 'single-line'\n[format.math]\nline-width = 120\n",
                "[format]\nwrap = 'preserve'\n[format.math]\nwrap = 'auto'\n",
                MathWrap::Preserve,
            ),
        ] {
            fs::write(&base, parent_settings).unwrap();
            fs::write(&child, format!("extend = 'base.toml'\n{child_settings}")).unwrap();

            let options = Config::load_from(&child).unwrap().format.format_options();
            assert_eq!(
                options.style.math_wrap.resolve(options.style.wrap),
                expected
            );
            assert_eq!(options.math_line_width, Some(120));
        }
    }

    #[test]
    fn extend_follows_transitive_chain() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.toml"), "[format]\nwrap = 'stable'\n").unwrap();
        fs::write(
            dir.path().join("b.toml"),
            "extend = 'a.toml'\n[format]\nline-width = 42\n",
        )
        .unwrap();
        let child = dir.path().join("badness.toml");
        fs::write(&child, "extend = 'b.toml'\n").unwrap();
        let (config, paths) = Config::load_from_with_paths(&child).unwrap();
        assert_eq!(config.format.line_width, Some(42));
        assert_eq!(config.format.wrap, Some(WrapModeConfig::Stable));
        assert_eq!(
            paths,
            [child, dir.path().join("b.toml"), dir.path().join("a.toml")]
        );
    }

    #[test]
    fn extend_select_accumulates_while_select_and_ignore_replace() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("base.toml"),
            "[lint]\nselect = ['duplicate-label']\nextend-select = ['dash-length']\nignore = ['ellipsis']\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("middle.toml"),
            "extend = 'base.toml'\n[lint]\nextend-select = ['hard-coded-reference']\n",
        )
        .unwrap();
        let child = dir.path().join("badness.toml");
        for additions in ["[]", "['ellipsis']"] {
            fs::write(
                &child,
                format!(
                    "extend = 'middle.toml'\n[lint]\nselect = []\nextend-select = {additions}\nignore = []\n"
                ),
            )
            .unwrap();
            let config = Config::load_from(&child).unwrap();
            assert_eq!(config.lint.select, Some(vec![]));
            assert!(config.lint.ignore.is_empty());
            let mut expected = vec!["dash-length", "hard-coded-reference"];
            if additions != "[]" {
                expected.push("ellipsis");
            }
            assert_eq!(config.lint.extend_select, expected);
        }
    }

    #[test]
    fn extend_reports_cycles_and_missing_files() {
        let dir = tempdir().unwrap();
        let child = dir.path().join("badness.toml");
        fs::write(&child, "extend = 'missing.toml'\n").unwrap();
        let err = Config::load_from(&child).unwrap_err().to_string();
        assert!(err.contains("missing.toml"), "{err}");

        fs::write(&child, "extend = 'base.toml'\n").unwrap();
        fs::write(dir.path().join("base.toml"), "extend = 'badness.toml'\n").unwrap();
        let err = Config::load_from(&child).unwrap_err().to_string();
        assert!(err.contains("cycle"), "{err}");
        assert!(err.contains("base.toml"), "{err}");
    }

    #[test]
    fn extend_rejects_non_string_and_reports_base_parse_errors() {
        let dir = tempdir().unwrap();
        let child = dir.path().join("badness.toml");
        fs::write(&child, "extend = 42\n").unwrap();
        let err = Config::load_from(&child).unwrap_err().to_string();
        assert!(err.contains("extend"), "{err}");

        let base = dir.path().join("base.toml");
        fs::write(&child, "extend = 'base.toml'\n").unwrap();
        fs::write(&base, "[format\n").unwrap();
        let err = Config::load_from(&child).unwrap_err().to_string();
        assert!(err.contains(&base.display().to_string()), "{err}");
    }

    #[test]
    fn default_config_matches_format_style_defaults() {
        let config = Config::default();
        let style = FormatStyle::from(&config.format);
        assert_eq!(style.line_width, FormatStyle::default().line_width);
        assert_eq!(style.indent_width, FormatStyle::default().indent_width);
        assert_eq!(style.item_indent, FormatStyle::default().item_indent);
    }

    #[test]
    fn empty_file_yields_defaults() {
        let config = parse("").expect("parse");
        assert_eq!(config, Config::default());
    }

    #[test]
    fn parses_minimal_format_section() {
        let config = parse("[format]\nline-width = 100\n").expect("parse");
        let style = FormatStyle::from(&config.format);
        assert_eq!(style.line_width, 100);
        assert_eq!(style.indent_width, 2);
    }

    #[test]
    fn parses_indent_width() {
        let config = parse("[format]\nindent-width = 4\n").expect("parse");
        let style = FormatStyle::from(&config.format);
        assert_eq!(style.indent_width, 4);
        assert_eq!(style.line_width, 80);
    }

    #[test]
    fn widths_distinguish_omitted_keys_from_explicit_defaults() {
        for text in ["", "[format]\n", "[lint]\nignore = []\n"] {
            let config = parse(text).unwrap();
            assert_eq!(config.format.line_width, None);
            assert_eq!(config.format.indent_width, None);
        }
        let config = parse("[format]\nline-width = 80\nindent-width = 2\n").unwrap();
        assert_eq!(config.format.line_width, Some(80));
        assert_eq!(config.format.indent_width, Some(2));
    }

    #[test]
    fn parses_item_indent() {
        let config = parse("[format]\nitem-indent = \"indent\"\n").expect("parse");
        let style = FormatStyle::from(&config.format);
        assert_eq!(style.item_indent, ItemIndent::Indent);
    }

    #[test]
    fn rejects_unknown_item_indent() {
        assert!(parse("[format]\nitem-indent = \"same\"\n").is_err());
    }

    #[test]
    fn wrap_defaults_to_none() {
        let config = parse("[format]\n").expect("parse");
        assert_eq!(config.format.wrap, None);
    }

    #[test]
    fn rejects_texmf_section() {
        // `[texmf]` moved to the LSP editor settings (it is machine configuration,
        // not project data); a leftover section is surfaced, not silently ignored.
        assert!(parse("[texmf]\nenabled = false\n").is_err());
    }

    #[test]
    fn build_aux_dir_defaults_to_none() {
        let config = parse("").expect("parse");
        assert_eq!(config.build, BuildConfig::default());
    }

    #[test]
    fn parses_build_section() {
        let config = parse(
            "[build]\naux-dir = \"out\"\npdf-dir = \"out\"\npdf-filename = \"thesis.pdf\"\nroot = \"main.tex\"\n",
        )
        .expect("parse");
        assert_eq!(config.build.aux_dir, Some(PathBuf::from("out")));
        assert_eq!(config.build.pdf_dir, Some(PathBuf::from("out")));
        assert_eq!(config.build.pdf_filename, Some("thesis.pdf".to_owned()));
        assert_eq!(config.build.root, Some(PathBuf::from("main.tex")));
    }

    #[test]
    fn rejects_a_pdf_filename_carrying_a_directory() {
        for name in ["out/thesis.pdf", ""] {
            let err = parse(&format!("[build]\npdf-filename = \"{name}\"\n"))
                .expect_err("a path is not a bare file name");
            assert!(
                matches!(err, ConfigError::InvalidValue { field, .. } if field == "pdf-filename"),
                "unexpected error for `{name}`: {err}"
            );
        }
    }

    #[test]
    fn rejects_an_unknown_build_key() {
        assert!(parse("[build]\npdf-directory = \"out\"\n").is_err());
    }

    #[test]
    fn parses_wrap_variants() {
        for (key, expected) in [
            ("reflow", WrapModeConfig::Reflow),
            ("stable", WrapModeConfig::Stable),
            ("sentence", WrapModeConfig::Sentence),
            ("sentence-wrap", WrapModeConfig::SentenceWrap),
            ("semantic", WrapModeConfig::Semantic),
            ("semantic-wrap", WrapModeConfig::SemanticWrap),
            ("preserve", WrapModeConfig::Preserve),
        ] {
            let text = format!("[format]\nwrap = \"{key}\"\n");
            let config = parse(&text).unwrap_or_else(|e| panic!("parse {key}: {e}"));
            assert_eq!(config.format.wrap, Some(expected), "for {key}");
            assert_eq!(WrapMode::from(expected), expected_wrap_mode(key));
        }
    }

    fn expected_wrap_mode(key: &str) -> WrapMode {
        match key {
            "reflow" => WrapMode::Reflow,
            "stable" => WrapMode::Stable,
            "sentence" => WrapMode::Sentence,
            "sentence-wrap" => WrapMode::SentenceWrap,
            "semantic" => WrapMode::Semantic,
            "semantic-wrap" => WrapMode::SemanticWrap,
            "preserve" => WrapMode::Preserve,
            other => panic!("unexpected {other}"),
        }
    }

    #[test]
    fn rejects_unknown_wrap() {
        let err = parse("[format]\nwrap = \"smart\"\n").expect_err("unknown variant");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn parses_math_wrap_variants() {
        for (key, expected) in [
            ("auto", MathWrapConfig::Auto),
            ("preserve", MathWrapConfig::Preserve),
            ("single-line", MathWrapConfig::SingleLine),
            ("break", MathWrapConfig::Break),
        ] {
            let text = format!("[format]\nmath-wrap = \"{key}\"\n");
            let config = parse(&text).unwrap_or_else(|e| panic!("parse {key}: {e}"));
            assert_eq!(config.format.math_wrap, Some(expected), "for {key}");
        }
    }

    #[test]
    fn math_wrap_defaults_to_none_and_maps_to_auto() {
        let config = parse("[format]\n").expect("parse");
        assert_eq!(config.format.math_wrap, None);
        let style = FormatStyle::from(&config.format);
        assert_eq!(style.math_wrap, MathWrap::Auto);
    }

    #[test]
    fn nested_math_wrap_takes_precedence_in_the_same_file() {
        let config =
            parse("[format]\nmath-wrap = 'break'\n[format.math]\nwrap = 'preserve'\n").unwrap();
        assert_eq!(
            config.format.format_options().style.math_wrap,
            MathWrap::Preserve
        );
    }

    #[test]
    fn rejects_unknown_math_wrap() {
        let err = parse("[format]\nmath-wrap = \"never\"\n").expect_err("unknown variant");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn parses_line_ending_variants() {
        for (key, expected) in [
            ("auto", LineEndingConfig::Auto),
            ("lf", LineEndingConfig::Lf),
            ("crlf", LineEndingConfig::Crlf),
            ("native", LineEndingConfig::Native),
        ] {
            let text = format!("[format]\nline-ending = \"{key}\"\n");
            let config = parse(&text).unwrap_or_else(|e| panic!("parse {key}: {e}"));
            assert_eq!(config.format.line_ending, Some(expected), "for {key}");
            let style = FormatStyle::from(&config.format);
            assert_eq!(style.line_ending, LineEnding::from(expected), "for {key}");
        }
    }

    #[test]
    fn line_ending_defaults_to_none_and_maps_to_auto() {
        let config = parse("[format]\n").expect("parse");
        assert_eq!(config.format.line_ending, None);
        let style = FormatStyle::from(&config.format);
        assert_eq!(style.line_ending, LineEnding::Auto);
    }

    #[test]
    fn rejects_unknown_line_ending() {
        let err = parse("[format]\nline-ending = \"cr\"\n").expect_err("unknown variant");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn stable_wrap_target_sits_below_line_width() {
        let config = parse("[format]\nline-width = 100\nwrap = \"stable\"\n").expect("parse");
        let style = FormatStyle::from(&config.format);
        assert_eq!(config.format.wrap, Some(WrapModeConfig::Stable));
        assert_eq!(style.stable_wrap_target(), 85);
    }

    #[test]
    fn rejects_unknown_top_level_table() {
        let err = parse("[formatt]\nline-width = 80\n").expect_err("unknown table");
        match err {
            ConfigError::Parse { message, .. } => {
                assert!(message.contains("formatt"), "got: {message}");
            }
            other => panic!("expected Parse error, got {other:?}"),
        }
    }

    #[test]
    fn rejects_unknown_field_in_format() {
        let err = parse("[format]\nline-widht = 80\n").expect_err("unknown field");
        match err {
            ConfigError::Parse { message, .. } => {
                assert!(message.contains("line-widht"), "got: {message}");
            }
            other => panic!("expected Parse error, got {other:?}"),
        }
    }

    #[test]
    fn rejects_snake_case_keys() {
        // We use kebab-case in the schema; snake_case must be rejected so users get
        // a clear error instead of silent fallthrough to defaults.
        let err = parse("[format]\nline_width = 80\n").expect_err("snake_case");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn lang_defaults_to_none_and_abbreviations_empty() {
        let config = parse("[format]\n").expect("parse");
        assert_eq!(config.format.lang, None);
        assert!(config.format.no_break_abbreviations.is_empty());
    }

    #[test]
    fn parses_lang_and_no_break_abbreviations() {
        let text = "[format]\nwrap = \"sentence\"\nlang = \"de\"\n\n\
                    [format.no-break-abbreviations]\n\
                    default = [\"ibid.\"]\n\
                    de = [\"bzw.\", \"Abb.\"]\n";
        let config = parse(text).expect("parse");
        assert_eq!(config.format.lang.as_deref(), Some("de"));
        assert_eq!(
            config.format.no_break_abbreviations.get("default"),
            Some(&vec!["ibid.".to_string()])
        );
        assert_eq!(
            config.format.no_break_abbreviations.get("de"),
            Some(&vec!["bzw.".to_string(), "Abb.".to_string()])
        );
    }

    #[test]
    fn accepts_unlimited_line_width() {
        let config = parse("[format]\nline-width = 0\n").expect("unlimited width");
        assert_eq!(config.format.line_width, Some(0));
        assert_eq!(FormatStyle::from(&config.format).line_width, 0);
    }

    #[test]
    fn rejects_huge_line_width() {
        let err = parse("[format]\nline-width = 10000\n").expect_err("too big");
        assert!(matches!(
            err,
            ConfigError::InvalidValue {
                field: "line-width",
                ..
            }
        ));
    }

    #[test]
    fn rejects_negative_width_as_parse_error() {
        // u32 deserialization rejects negatives at the type layer.
        let err = parse("[format]\nline-width = -1\n").expect_err("negative");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn exclude_defaults_to_none_and_uses_builtin_set() {
        let config = Config::default();
        assert_eq!(config.exclude, None);
        assert!(config.extend_exclude.is_empty());
        // With no `exclude`, the base list is the built-in defaults.
        assert_eq!(
            config.exclude_patterns(&[]),
            DEFAULT_EXCLUDE
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn present_exclude_replaces_defaults() {
        let config = parse("exclude = [\"vendor/\"]\n").expect("parse");
        assert_eq!(
            config.exclude.as_deref(),
            Some(&["vendor/".to_string()][..])
        );
        assert_eq!(config.exclude_patterns(&[]), vec!["vendor/".to_string()]);
    }

    #[test]
    fn empty_exclude_drops_defaults() {
        let config = parse("exclude = []\n").expect("parse");
        assert_eq!(config.exclude.as_deref(), Some(&[][..]));
        assert!(config.exclude_patterns(&[]).is_empty());
    }

    #[test]
    fn extend_exclude_is_additive_over_defaults() {
        let config = parse("extend-exclude = [\"build/\"]\n").expect("parse");
        let mut expected: Vec<String> = DEFAULT_EXCLUDE.iter().map(|p| p.to_string()).collect();
        expected.push("build/".to_string());
        assert_eq!(config.exclude_patterns(&[]), expected);
    }

    #[test]
    fn extend_exclude_layers_on_present_exclude_then_cli() {
        let config =
            parse("exclude = [\"vendor/\"]\nextend-exclude = [\"build/\"]\n").expect("parse");
        assert_eq!(
            config.exclude_patterns(&["tmp/".to_string()]),
            vec![
                "vendor/".to_string(),
                "build/".to_string(),
                "tmp/".to_string(),
            ]
        );
    }

    #[test]
    fn rejects_exclude_under_format() {
        // `exclude` is a top-level key (it governs both format and lint), never
        // nested under `[format]`.
        let err = parse("[format]\nexclude = [\"x\"]\n").expect_err("exclude is top-level");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn accepts_empty_lint_section() {
        let config = parse("[lint]\n").expect("parse");
        assert_eq!(config.lint, LintConfig::default());
    }

    #[test]
    fn rejects_unknown_field_in_lint() {
        let err = parse("[lint]\nstyle = \"strict\"\n").expect_err("unknown field");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn parses_lint_select() {
        let config = parse("[lint]\nselect = [\"duplicate-label\"]\n").expect("parse");
        assert_eq!(
            config.lint.select.as_deref(),
            Some(&["duplicate-label".to_string()][..])
        );
    }

    #[test]
    fn parses_lint_ignore() {
        let config = parse("[lint]\nignore = [\"deprecated-command\"]\n").expect("parse");
        assert_eq!(config.lint.ignore, vec!["deprecated-command".to_string()]);
    }

    #[test]
    fn parse_error_reports_file_path_and_line() {
        let path = Path::new("/tmp/oops.toml");
        let err = Config::parse_str("[format]\nbogus = 1\n", path).expect_err("bad field");
        let rendered = err.to_string();
        assert!(rendered.starts_with("/tmp/oops.toml:"));
    }

    #[test]
    fn load_from_missing_file_returns_io_error() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("nope.toml");
        let err = Config::load_from(&path).expect_err("missing file");
        assert!(matches!(err, ConfigError::Io { .. }));
    }

    #[test]
    fn discover_finds_config_in_parent() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join(CONFIG_FILE_NAME),
            "[format]\nline-width = 70\n",
        )
        .unwrap();
        let nested = dir.path().join("a").join("b");
        fs::create_dir_all(&nested).unwrap();

        let (path, config) = Config::discover(&nested).expect("discover").expect("found");
        assert_eq!(
            path,
            dir.path().canonicalize().unwrap().join(CONFIG_FILE_NAME)
        );
        assert_eq!(config.format.line_width, Some(70));
    }

    #[test]
    fn discover_stops_at_git_boundary() {
        let dir = tempdir().unwrap();
        // Ancestor sets a config we must NOT pick up.
        fs::write(
            dir.path().join(CONFIG_FILE_NAME),
            "[format]\nline-width = 70\n",
        )
        .unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let nested = repo.join("src");
        fs::create_dir_all(&nested).unwrap();

        let found = Config::discover(&nested).expect("discover");
        assert!(
            found.is_none(),
            "should stop at .git boundary, got {found:?}"
        );
    }

    #[test]
    fn discover_prefers_config_at_repo_root() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::write(repo.join(CONFIG_FILE_NAME), "[format]\nline-width = 70\n").unwrap();
        let nested = repo.join("src");
        fs::create_dir_all(&nested).unwrap();

        let (path, config) = Config::discover(&nested).expect("discover").expect("found");
        assert_eq!(path, repo.canonicalize().unwrap().join(CONFIG_FILE_NAME));
        assert_eq!(config.format.line_width, Some(70));
    }

    #[test]
    fn resolve_no_config_returns_defaults() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join(CONFIG_FILE_NAME),
            "[format]\nline-width = 20\n",
        )
        .unwrap();
        let (config, source) = Config::resolve(None, true, dir.path()).expect("resolve");
        assert_eq!(config, Config::default());
        assert_eq!(source, ConfigSource::None);
    }

    #[test]
    fn resolve_explicit_overrides_discovery() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join(CONFIG_FILE_NAME),
            "[format]\nline-width = 20\n",
        )
        .unwrap();
        let explicit = dir.path().join("custom.toml");
        fs::write(&explicit, "[format]\nline-width = 40\n").unwrap();

        let (config, source) =
            Config::resolve(Some(&explicit), false, dir.path()).expect("resolve");
        assert_eq!(config.format.line_width, Some(40));
        assert_eq!(source, ConfigSource::Explicit(explicit.clone()));
    }

    #[test]
    fn resolve_discovers_when_no_explicit_and_not_disabled() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join(CONFIG_FILE_NAME),
            "[format]\nline-width = 50\n",
        )
        .unwrap();
        let (config, source) = Config::resolve(None, false, dir.path()).expect("resolve");
        assert_eq!(config.format.line_width, Some(50));
        assert!(matches!(source, ConfigSource::Discovered(_)));
    }

    /// A project directory bounded by a `.git` entry, so the discovery walk in
    /// the global-fallback tests never escapes the tempdir.
    fn bounded_project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        (dir, repo)
    }

    fn write_global(dir: &Path) -> PathBuf {
        let global = dir.join("config-home").join("badness").join("config.toml");
        fs::create_dir_all(global.parent().unwrap()).unwrap();
        fs::write(&global, "[format]\nline-width = 66\n").unwrap();
        global
    }

    #[test]
    fn resolve_falls_back_to_global_config() {
        let (dir, repo) = bounded_project();
        let global = write_global(dir.path());

        let (config, source) =
            Config::resolve_with_fallbacks(None, false, &repo, None, Some(&global))
                .expect("resolve");
        assert_eq!(config.format.line_width, Some(66));
        assert_eq!(source, ConfigSource::Global(global.clone()));
        // Global config has no project location: excludes anchor at the caller.
        assert_eq!(source.exclude_root(&repo), repo.as_path());
    }

    #[test]
    fn discovered_config_beats_global() {
        let (dir, repo) = bounded_project();
        let global = write_global(dir.path());
        fs::write(repo.join(CONFIG_FILE_NAME), "[format]\nline-width = 50\n").unwrap();

        let (config, source) =
            Config::resolve_with_fallbacks(None, false, &repo, None, Some(&global))
                .expect("resolve");
        assert_eq!(config.format.line_width, Some(50));
        assert!(matches!(source, ConfigSource::Discovered(_)));
    }

    #[test]
    fn no_config_skips_global() {
        let (dir, repo) = bounded_project();
        let global = write_global(dir.path());

        let (config, source) =
            Config::resolve_with_fallbacks(None, true, &repo, None, Some(&global))
                .expect("resolve");
        assert_eq!(config, Config::default());
        assert_eq!(source, ConfigSource::None);
    }

    #[test]
    fn broken_global_config_is_an_error() {
        let (dir, repo) = bounded_project();
        let global = dir
            .path()
            .join("config-home")
            .join("badness")
            .join("config.toml");
        fs::create_dir_all(global.parent().unwrap()).unwrap();
        fs::write(&global, "[format]\nline-widht = 80\n").unwrap();

        let err = Config::resolve_with_fallbacks(None, false, &repo, None, Some(&global))
            .expect_err("typo'd global config must not be silently ignored");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    fn write_env_config(dir: &Path) -> PathBuf {
        let env = dir.join("synced").join("badness.toml");
        fs::create_dir_all(env.parent().unwrap()).unwrap();
        fs::write(&env, "[format]\nline-width = 44\n").unwrap();
        env
    }

    #[test]
    fn env_config_beats_global() {
        let (dir, repo) = bounded_project();
        let env = write_env_config(dir.path());
        let global = write_global(dir.path());

        let (config, source) =
            Config::resolve_with_fallbacks(None, false, &repo, Some(&env), Some(&global))
                .expect("resolve");
        assert_eq!(config.format.line_width, Some(44));
        assert_eq!(source, ConfigSource::Env(env.clone()));
        // Env config has no project location: excludes anchor at the caller.
        assert_eq!(source.exclude_root(&repo), repo.as_path());
    }

    #[test]
    fn discovered_config_beats_env() {
        let (dir, repo) = bounded_project();
        let env = write_env_config(dir.path());
        fs::write(repo.join(CONFIG_FILE_NAME), "[format]\nline-width = 50\n").unwrap();

        let (config, source) =
            Config::resolve_with_fallbacks(None, false, &repo, Some(&env), None).expect("resolve");
        assert_eq!(config.format.line_width, Some(50));
        assert!(matches!(source, ConfigSource::Discovered(_)));
    }

    #[test]
    fn explicit_config_beats_env() {
        let (dir, repo) = bounded_project();
        let env = write_env_config(dir.path());
        let explicit = dir.path().join("custom.toml");
        fs::write(&explicit, "[format]\nline-width = 40\n").unwrap();

        let (config, source) =
            Config::resolve_with_fallbacks(Some(&explicit), false, &repo, Some(&env), None)
                .expect("resolve");
        assert_eq!(config.format.line_width, Some(40));
        assert_eq!(source, ConfigSource::Explicit(explicit.clone()));
    }

    #[test]
    fn no_config_skips_env() {
        let (dir, repo) = bounded_project();
        let env = write_env_config(dir.path());

        let (config, source) =
            Config::resolve_with_fallbacks(None, true, &repo, Some(&env), None).expect("resolve");
        assert_eq!(config, Config::default());
        assert_eq!(source, ConfigSource::None);
    }

    #[test]
    fn missing_env_config_is_an_error() {
        let (dir, repo) = bounded_project();
        let env = dir.path().join("nowhere").join("badness.toml");
        let global = write_global(dir.path());

        // A set but dangling `$BADNESS_CONFIG` must not silently fall through
        // to the global config or the defaults.
        let err = Config::resolve_with_fallbacks(None, false, &repo, Some(&env), Some(&global))
            .expect_err("typo'd $BADNESS_CONFIG path must not be silently ignored");
        assert!(matches!(err, ConfigError::Io { .. }));
    }

    #[test]
    fn broken_env_config_is_an_error() {
        let (dir, repo) = bounded_project();
        let env = dir.path().join("synced").join("badness.toml");
        fs::create_dir_all(env.parent().unwrap()).unwrap();
        fs::write(&env, "[format]\nline-widht = 80\n").unwrap();

        let err = Config::resolve_with_fallbacks(None, false, &repo, Some(&env), None)
            .expect_err("broken $BADNESS_CONFIG file must not be silently ignored");
        assert!(matches!(err, ConfigError::Parse { .. }));
    }

    #[test]
    fn exclude_root_for_project_config_is_its_directory() {
        let source = ConfigSource::Discovered(PathBuf::from("/proj/badness.toml"));
        assert_eq!(
            source.exclude_root(Path::new("/elsewhere")),
            Path::new("/proj")
        );
        let explicit = ConfigSource::Explicit(PathBuf::from("/proj/custom.toml"));
        assert_eq!(
            explicit.exclude_root(Path::new("/elsewhere")),
            Path::new("/proj")
        );
        assert_eq!(
            ConfigSource::None.exclude_root(Path::new("/elsewhere")),
            Path::new("/elsewhere")
        );
    }

    // Declaration loading.

    #[test]
    fn a_project_declares_no_environments_by_default() {
        assert!(parse("").expect("parse").declarations().is_empty());
    }

    #[test]
    fn parses_an_environment_declared_by_behavior() {
        let config = parse("[environments.myenv]\nlike = \"align\"\n").expect("parse");
        let decls = config.declarations();
        assert_eq!(decls.environments["myenv"].like.as_deref(), Some("align"));
    }

    #[test]
    fn parses_a_declared_reference_command() {
        let config = parse("[commands.eqrefs]\nlike = \"cref\"\n").expect("parse");
        let decls = config.declarations();
        assert_eq!(decls.commands["eqrefs"].like.as_deref(), Some("cref"));
    }

    /// TOML literal strings are what spares users `"\\bea"`, and the leading
    /// backslash normalizes away either way.
    #[test]
    fn parses_delimiter_spellings_in_either_toml_string_form() {
        let config = parse("[environments.eqnarray]\nbegin = ['\\bea']\nend = [\"\\\\eea\"]\n")
            .expect("parse");
        let entry = &config.declarations().environments["eqnarray"];
        assert_eq!(entry.begin[0].as_str(), "bea");
        assert_eq!(entry.end[0].as_str(), "eea");
    }

    /// The `\startmyenv ... \endmyenv` shape from issue #109: behavior and
    /// spellings in one entry, keyed by the environment it is.
    #[test]
    fn parses_an_environment_declared_by_behavior_and_spellings() {
        let config = parse(
            "[environments.mytheorem]\nlike = \"theorem\"\nbegin = ['\\startmyenv']\nend = ['\\endmyenv']\n",
        )
        .expect("parse");
        let entry = &config.declarations().environments["mytheorem"];
        assert_eq!(entry.like.as_deref(), Some("theorem"));
        assert!(entry.has_delimiters());
    }

    #[test]
    fn a_misspelled_declaration_key_is_rejected() {
        let err = parse("[environments.myenv]\nliek = \"align\"\n")
            .expect_err("unknown key must not be silently ignored");
        assert!(matches!(err, ConfigError::Parse { .. }), "{err:?}");
        assert!(err.to_string().contains("liek"), "{err}");
    }

    /// An environment may legitimately be named after a config section, so the
    /// map must be its own table rather than sharing a key space with scalars.
    #[test]
    fn an_environment_may_be_named_like_a_config_section() {
        let config = parse("[environments.format]\nlike = \"center\"\n").expect("parse");
        assert!(config.declarations().environments.contains_key("format"));
        assert_eq!(config.format, FormatConfig::default());
    }

    /// The rules themselves are tested in `badness_parser::declarations`; what
    /// this pins is that loading a config *runs* them, so a broken declaration
    /// is reported at load rather than silently doing nothing to the document.
    #[test]
    fn a_broken_declaration_fails_at_load() {
        let err = parse("[environments.myenv]\nlike = \"algin\"\n")
            .expect_err("an unknown `like` target must not load");
        assert!(matches!(err, ConfigError::Declaration { .. }), "{err:?}");
        let rendered = err.to_string();
        assert!(rendered.contains("badness.toml"), "{rendered}");
        assert!(rendered.contains("environments.myenv.like"), "{rendered}");
        assert!(rendered.contains("algin"), "{rendered}");
    }

    /// Issue #117: an opener alone is a complete declaration because the
    /// literal `\end{eqnarray}` closes it.
    #[test]
    fn a_declared_opener_without_a_closer_loads() {
        let config = parse("[environments.eqnarray]\nbegin = ['\\bea']\n").expect("loads");
        let entry = &config.declarations().environments["eqnarray"];
        assert_eq!(
            entry.begin,
            vec![badness_parser::declarations::CommandName::new("bea")]
        );
        assert!(entry.end.is_empty());
    }
}
