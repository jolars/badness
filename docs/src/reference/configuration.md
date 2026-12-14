# Configuration reference

Use kebab-case for configuration keys in `badness.toml`. Badness reports an
error for an unknown key or section.

<!-- Preserve bookmarks to sections moved into the configuration guide. -->
<span id="discovery"></span> <span id="editor-support"></span>
<span id="vs-code-even-better-toml"></span>
<span id="inline-schema-directive"></span> <span id="other-editors"></span>

For configuration
[discovery](../guide/configuration.md#choose-the-configuration-source), project
setup, and [editor support](../guide/configuration.md#editor-support), see the
configuration guide.

## Top level

### `extend`

Load another config as a base. Relative `extend` paths start in the directory of
the file that sets `extend`. Absolute paths and paths starting with `~/` also
work. You can chain several files. Missing files and cycles are errors.

The child overrides individual settings, including arrays. `extend-exclude` and
`[lint] extend-select` append to the inherited lists. Entries in `[commands]`
and `[environments]` merge by name. In a project config, relative paths in
inherited settings use the selected config's directory.

**Default value**: unset

**Type**: string

**Example**:

```toml
extend = "../shared/badness.toml"

[format]
line-width = 100
```

### `exclude`

Gitignore-style patterns for files and directories that `format` and `lint` skip
during discovery. In a project config, patterns are relative to the
`badness.toml` directory. This list replaces the defaults. The CLI flag
`--exclude` adds patterns to the list.

Use a pattern such as `plots/*.pgf` to skip generated figures during discovery.

**Default value**: `[".git/"]`

**Type**: array of strings

**Example**:

```toml
exclude = ["vendor/", "old-drafts/"]
```

### `extend-exclude`

Extra patterns to add to [`exclude`](#exclude) or to the built-in defaults.

**Default value**: `[]`

**Type**: array of strings

**Example**:

```toml
extend-exclude = ["build/"]
```

## `[format]`

Options for `badness format`. CLI flags such as `--line-width` override their
settings for a single run.

### `line-width`

Target width for wrapping, from `0` to `1000`. This applies to prose, display
math, command arguments, and BibTeX values. Set `0` to turn off width-based
wrapping. The formatter still applies structural breaks and the breaks required
by the selected [`wrap`](#wrap) mode.

**Default value**: `80`

**Type**: integer

**Example**:

```toml
[format]
line-width = 100
```

### `indent-width`

Spaces per indent step. Must be between 1 and 1000.

**Default value**: `2`

**Type**: integer

**Example**:

```toml
[format]
indent-width = 4
```

### `skip-environments`

Preserve the source layout of every LaTeX environment in this list, including
its opening and closing commands and any nested content. Use exact,
case-sensitive names as they appear in `\begin{…}`. Include the `*` if you want
to match a starred name.

This applies to CLI and editor formatting. Badness still parses and lints these
environments, and label navigation works as usual. The document's
[`line-ending`](#line-ending) setting still applies.

**Default value**: `[]`

**Type**: array of strings

```toml
[format]
skip-environments = ["IEEEeqnarray", "align*"]
```

### `item-indent`

How continuation lines in list items are indented relative to the `\item`
command.

  | Mode     | Behavior                                                  |
  | -------- | --------------------------------------------------------- |
  | `hang`   | Align below the start of the body after a plain `\item `. |
  | `indent` | Add one `indent-width` step from the `\item` column.      |
  | `none`   | Align with the `\item` command.                           |

With `hang`, labels and Beamer overlays leave the alignment column fixed.

**Default value**: `"hang"`

**Type**: string

**Example**:

```toml
[format]
item-indent = "indent"
```

### `wrap`

Selects a wrapping preset for prose, LaTeX code, and display math. The rows
below describe the prose policy for each preset. `preserve` also preserves code
and display-math breaks. The other presets reflow code and display math.

Use `[format.prose]`, `[format.code]`, or `[format.math]` to override a single
domain.

  | Mode            | Behavior                                                                                      |
  | --------------- | --------------------------------------------------------------------------------------------- |
  | `reflow`        | Fill each line up to `line-width`.                                                            |
  | `stable`        | Favor existing line breaks while fitting the text to `line-width`.                            |
  | `preserve`      | Keep existing line breaks.                                                                    |
  | `sentence`      | Put each sentence on one line, regardless of `line-width`.                                    |
  | `sentence-wrap` | Start each sentence on a new line and wrap long sentences at `line-width`.                    |
  | `semantic`      | Keep authored breaks and add sentence breaks, regardless of `line-width`.                     |
  | `semantic-wrap` | Keep authored breaks, start each sentence on a new line, and wrap long lines at `line-width`. |

With `line-width = 0`, `stable` keeps existing breaks, and `sentence-wrap` and
`semantic-wrap` behave like `sentence` and `semantic`, respectively. For
sentence detection, see [`lang`](#lang) and
[`no-break-abbreviations`](#no-break-abbreviations).

If you previously used `wrap = "semantic"` with a positive `line-width`, switch
to `wrap = "semantic-wrap"` to keep width-based wrapping.

**Default value**: unset (`reflow`)

**Type**: string

**Example**:

```toml
[format]
wrap = "stable"
```

### Wrapping by domain

Each table accepts `wrap` and `line-width`. An omitted policy comes from
`[format].wrap`. An omitted width inherits `[format].line-width`. Set a domain
width to `0` to disable width-based breaks in that domain.

- `[format.prose]` accepts all the prose policies listed above. It covers
  paragraphs, list-item prose, and recognized prose arguments. An explicit
  positive prose width with `sentence` or `semantic` produces a warning. Use
  `sentence-wrap` or `semantic-wrap` to wrap to that width.
- `[format.code]` accepts `reflow` and `preserve`. Reflow uses the safe break
  points of supported commands and code environments. Preserve keeps authored
  code lines where possible. Structural layout and indentation still apply.
- `[format.math]` controls line breaks in single-formula displays such as
  `\[…\]`, `$$…$$`, and `equation`. It accepts `reflow`, `preserve`,
  `single-line`, and `auto`. Alignment grids and inline math have their own
  layouts. See [Display math](#display-math) for the available policies.

```toml
[format]
line-width = 80
wrap = "reflow"

[format.prose]
wrap = "semantic-wrap"
line-width = 100

[format.code]
wrap = "preserve"

[format.math]
wrap = "reflow"
line-width = 120
```

On the CLI, `--wrap` overrides the preset and the prose and code policies,
`--math-wrap` overrides the math policy, and `--line-width` applies to every
domain for that invocation.

<span id="math-wrap"></span>

### Display math

  | Mode          | Behavior                                                                                     |
  | ------------- | -------------------------------------------------------------------------------------------- |
  | `auto`        | Use `preserve` for the [`wrap`](#wrap) preset `preserve`. Use `reflow` for other presets.    |
  | `preserve`    | Keep the existing breaks.                                                                    |
  | `single-line` | Keep the formula on one line, even if it exceeds `line-width`.                               |
  | `reflow`      | Wrap long formulas before top-level relations and binary operators. Align chained relations. |

**Default value**: `"auto"`

```toml
[format.math]
wrap = "preserve"
```

Set `wrap = "auto"` in a child config to use the preset again after inheriting a
math policy through [`extend`](#extend).

`[format].math-wrap` is a compatibility alias. Its `break` value means
`[format.math] wrap = "reflow"`. The child config wins across an `extend` chain
regardless of which spelling either file uses. If a single file sets both keys,
`[format.math].wrap` wins.

### `line-ending`

Line endings in the formatted output.

  | Mode     | Behavior                                                            |
  | -------- | ------------------------------------------------------------------- |
  | `auto`   | Use CRLF if the input's first line break is CRLF. Otherwise use LF. |
  | `lf`     | Use `\n`.                                                           |
  | `crlf`   | Use `\r\n`.                                                         |
  | `native` | Use `\r\n` on Windows and `\n` elsewhere.                           |

Protected BibTeX regions keep their original line endings. When one appears at
the start of the output, `auto` uses its first line break if it has one. See
[BibTeX format suppression](../guide/formatting.md#bibtex-format-suppression).

**Default value**: `"auto"`

**Type**: `"auto" | "lf" | "crlf" | "native"`

**Example**:

```toml
[format]
line-ending = "lf"
```

### `lang`

Language code for detecting sentence breaks in the sentence and semantic wrap
modes. Badness uses the first part of the code, such as `de` in `de-AT`.
Built-in profiles cover Czech, English, French, German, and Spanish. Other
languages use the English profile.

**Default value**: unset (English)

**Type**: string

**Example**:

```toml
[format]
lang = "de"
```

### `no-break-abbreviations`

Extra abbreviations to skip when looking for sentence endings in the sentence
and semantic wrap modes. Use a language code for a specific language or
`default` for all languages.

**Default value**: `{}`

**Type**: table of string arrays, keyed by language code or `default`

**Example**:

```toml
[format.no-break-abbreviations]
default = ["ibid."]         # applied to every document
de = ["bzw.", "Abb."]       # applied only when lang resolves to German
```

## `[lint]`

Choose which rules `badness lint` runs. For rule IDs and defaults, see the
[LaTeX](linter-rules.md) and [BibTeX](bib-linter-rules.md) rule references.

### `select`

Base rule ids to enable. When set, this replaces the default rule set. An empty
`select = []` disables the defaults. [`extend-select`](#extend-select) can still
add rules, and [`ignore`](#ignore) takes precedence over both lists.

**Default value**: unset (all default-enabled rules run)

**Type**: array of strings

**Example**:

```toml
[lint]
select = ["deprecated-command", "dollar-display-math"]
```

### `extend-select`

Additional rules to run alongside [`select`](#select) or the defaults. Entries
accumulate across files linked by [`extend`](#extend). The repeatable CLI flag
`--extend-select` adds more entries.

**Default value**: `[]`

**Type**: array of strings

**Example**:

```toml
[lint]
extend-select = ["dash-length"]
```

### `ignore`

Rule ids to disable, including those added by [`extend-select`](#extend-select).
Applied after [`select`](#select) or the defaults and `extend-select`.

**Default value**: `[]`

**Type**: array of strings

**Example**:

```toml
[lint]
ignore = ["missing-nonbreaking-space"]
```

## `[build]`

Tell the language server where to find the main document, `.aux` files for label
and section numbers, and the compiled PDF for [forward
search](../guide/language-server.md#forward-and-inverse-search).

### `aux-dir`

Directory containing `.aux` files, such as latexmk's `-auxdir` or `-outdir`.
Relative paths start in the root document's directory.

**Default value**: unset (sibling `.aux` files)

**Type**: path

**Example**:

```toml
[build]
aux-dir = "out"
```

### `pdf-dir`

Directory containing the compiled PDF, such as latexmk's `-outdir`. Relative
paths start in the root document's directory.

**Default value**: unset (the root document's own directory)

**Type**: path

**Example**:

```toml
[build]
pdf-dir = "out"
```

### `pdf-filename`

Name of the compiled PDF, for example when using latexmk's `-jobname`. Use a
file name here and `pdf-dir` for its directory. Badness adds `.pdf` if you omit
the extension.

**Default value**: unset (`<root document stem>.pdf`)

**Type**: string

**Example**:

```toml
[build]
pdf-filename = "thesis.pdf"
```

### `root`

Path to the main `.tex` file you compile. Relative paths start in the
`badness.toml` directory. Set this when the language server needs help finding
the main file, for example when you edit chapters in a separate directory.

**Default value**: unset (infer from files the language server has loaded)

**Type**: path

**Example**:

```toml
[build]
root = "main.tex"
```

## `[commands]`

Tell Badness which custom commands take label or citation keys in their first
braced argument. This enables lint checks, navigation, rename, and key
completion. Use a custom control word without its leading backslash as the table
name.

### Command `like`

Required for each entry. Name a reference or citation command that Badness
already recognizes. Use `ref` or `eqref` for a single label, `cref` for a
comma-separated list of labels, or `parencite` for a comma-separated list of
bibliography keys. `nocite` also accepts `*`.

**Type**: string

**Example**:

```toml
[commands.eqrefs]
like = "cref"
```

A declaration supplies the key behavior for a project command even when its
name appears in the built-in catalog. If the declaration gives a recognized
command the same key-list behavior, Badness keeps its built-in interpretation.
For example, existing `like = "cref"` entries for `Cpageref` and
`labelcpageref` are redundant.

## `[environments]`

Describe custom environments and the commands that open or close them. Name each
table after the environment as it appears in `\begin{…}`. Declarations apply to
formatting, linting, and the language server.

Use [`like`](#like) to copy a built-in environment's behavior. Use
[`begin`](#begin) or [`end`](#end) to add aliases to an argument-free,
non-verbatim environment. To add aliases to a custom environment, set `like`
too.

Each alias must be a unique custom control word, such as `'\bea'` or `'bea'`.
Use single quotes to write a literal backslash. You can mix aliases with the
usual `\begin{…}` and `\end{…}` and list any number on either side.

A delimiter alias can use a spelling from the built-in catalog. Badness still
requires a matching delimiter in the source before treating it as an
environment. The lexer and parser reserve structural names such as
`\begin`, `\end`, `\iftrue`, and `\verb`.

### `like`

The built-in environment whose behavior to copy. The declaration takes
precedence when the declared name also appears in the built-in catalog.
For example, `like = "align"` uses math alignment, and `like = "lstlisting"`
treats the body as verbatim.

**Default value**: unset

**Type**: string

**Example**:

```toml
[environments.mycode]
like = "lstlisting"
```

For an environment created with `\NewTasksEnvironment` or
`\RenewTasksEnvironment` and the default `\task` separator, use `like = "tasks"`
to keep the column count on the opening line and format each task as a list
item.

### `begin`

Commands that open the environment in place of `\begin{…}`. With the example
below, `\bsplit` opens an environment you can close with `\end{split}`.

**Default value**: `[]`

**Type**: array of strings (control words)

**Example**:

```toml
[environments.split]
begin = ['\bsplit']
```

### `end`

Commands that close the environment in place of `\end{…}`. A closing alias works
with `\begin{…}` or any opening alias for the same environment.

**Default value**: `[]`

**Type**: array of strings (control words)

**Example**:

```toml
[environments.eqnarray]
begin = ['\bea']
end = ['\eea']
```
