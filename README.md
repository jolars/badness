# Badness <picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jolars/badness/main/branding/logo-dark.svg"><img src="https://raw.githubusercontent.com/jolars/badness/main/branding/logo.svg" align="right" width="120" alt="" /></picture>

[![CI](https://img.shields.io/github/actions/workflow/status/jolars/badness/build-and-test.yml?branch=main&label=CI)](https://github.com/jolars/badness/actions/workflows/build-and-test.yml)
[![Crates.io](https://img.shields.io/crates/v/badness.svg?logo=rust)](https://crates.io/crates/badness)
[![Open
VSX](https://img.shields.io/open-vsx/v/jolars/badness?logo=vsix)](https://open-vsx.org/extension/jolars/badness)
[![VS
Code](https://vsmarketplacebadges.dev/version-short/jolars.badness.svg?logo=vsix)](https://marketplace.visualstudio.com/items?itemName=jolars.badness)
[![PyPi](https://img.shields.io/pypi/v/badness?logo=python&label=PyPi)](https://pypi.org/project/badness/)
[![npm](https://img.shields.io/npm/v/badness?logo=npm&label=npm)](https://www.npmjs.com/package/badness)
[![DOI](https://img.shields.io/badge/DOI-10.5281%2Fzenodo.20664708-blue)](https://doi.org/10.5281/zenodo.20664708)

Badness is a language server, formatter, and linter for LaTeX. It is designed to
be fast, robust, and memory efficient. It bundles three tools in one:

- **Formatter** (`badness format`): opinionated, deterministic, and rule-based
  layout.
- **Linter** (`badness lint`): syntax errors and best practices.
- **Language server** (`badness lsp`): both of the above, plus information on
  hovering, symbol outlines, go-to-definitions, code actions, and much more.

The architecture is modeled after
[rust-analyzer](https://rust-analyzer.github.io/), relying on a incremental
parser that forms a full concrete syntax tree of the document, and then using
that tree to provide formatting, linting, and language server features. It is
designed to used both inside your editor and on the command line, and is fast
enough to provide real-time analysis after every keystroke and formatting on
save, even for large documents and complex projects.

The audience for Badness is both authors who write LaTeX documents (`.tex` and
`.bib` files) and developers who write LaTeX packages (`.sty`, `.cls`, `.dtx`,
and `.ins` files), and provides support both for the newer LaTeX3 programming
layer and the older LaTeX2e layer.

## Installation

Badness is available from several sources:

- **crates.io**: `cargo install badness`
- **Homebrew**: `brew install jolars/tap/badness`
- **npm**: `npm install -g badness` (bundles a prebuilt binary)
- **PyPI**: `uv tool install badness`/`pipx install badness`
- **mise/Aqua**: see the [installation
  guide](https://badness.dev/guide/installation#mise-and-aqua)
- **Prebuilt binaries**: from the [releases
  page](https://github.com/jolars/badness/releases)
- **VS Code/Open VSX**: the [**Badness**
  extension](https://marketplace.visualstudio.com/items?itemName=jolars.badness)
  (also works in Positron and Cursor)
- **NixOS**: the `badness` package on
  [Nixpkgs](https://search.nixos.org/packages?channel=unstable&show=badness&from=0&size=50&sort=relevance&type=packages)
- **From source**: `cargo install --path .` in a checkout

### Install Script

The installer scripts pick the right release artifact for your platform and
install to a user-local directory by default. They download the matching Badness
CLI release asset and verify its checksum. If you prefer, download and inspect
the script before running it.

For macOS and Linux:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://badness.dev/install | sh
```

For Windows PowerShell:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://badness.dev/install.ps1 | iex"
```

The VS Code/Open VSX extension bundles the `badness` binary and starts the
language server automatically when you open a supported LaTeX or BibTeX file:
`.tex`, `.sty`, `.cls`, `.dtx`, `.ins`, or `.bib`.

## Usage

```sh
# Format a file in place (or `badness format -` for stdin → stdout)
badness format paper.tex

# Verify formatting without writing, showing diffs
badness format --check bibliography.bib

# Lint, reporting parse diagnostics
badness lint paper.tex

# Fix lint issues in place
badness lint --fix paper.tex
```

Formatting is configurable via a TOML file named `badness.toml`. See the
documentation for the full reference.

## Editor Integration

The language server runs over stdio (`badness lsp`); see the [editor setup
guide](https://badness.dev/guide/editor-setup) for instructions on how to
integrate with your editor.

For Neovim, Badness is included in
[nvim-lspconfig](https://github.com/neovim/nvim-lspconfig/blob/master/lsp/badness.lua)
and
[Mason](https://github.com/mason-org/mason-registry/blob/main/packages/badness/package.yaml).
See the [Neovim setup guide](https://badness.dev/guide/editor-setup#neovim).

Badness is also available in Zed. See the [Zed setup
guide](https://badness.dev/guide/editor-setup#zed).

## Pre-Commit Hook

[badness-pre-commit](https://github.com/jolars/badness-pre-commit) provides
[pre-commit](https://pre-commit.com) hooks for linting and formatting. It
installs a prebuilt binary wheel from PyPI, so no Rust toolchain or LaTeX
distribution is required:

```yaml
repos:
  - repo: https://github.com/jolars/badness-pre-commit
    rev: v1.0.0
    hooks:
      - id: badness-lint
      - id: badness-format
```

See the [pre-commit guide](https://badness.dev/guide/integrations#pre-commit)
for installation, optional fixes, and updates.

## GitHub Actions

[badness-action](https://github.com/jolars/badness-action) installs badness and
runs format and lint checks in CI:

```yaml
jobs:
  badness:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - uses: jolars/badness-action@v1
        with:
          version: v1.0.0
```

See the [integration guide](https://badness.dev/guide/integrations) for a
complete workflow, dprint setup, and using Badness inside Panache code blocks.

## Documentation

See <https://badness.dev/> for the full documentation, including a user guide,
reference, and developer guide.

To embed Badness in Rust, use [`badness-parser`](https://docs.rs/badness-parser)
for LaTeX and BibTeX parsing or
[`badness-formatter`](https://docs.rs/badness-formatter) for formatting. The
`badness` package installs the command-line executable.

## Citation

If you use Badness in your research, please cite the release you used. Select
that release in the [Zenodo archive](https://doi.org/10.5281/zenodo.20664708)
and export its citation. To cite Badness generally, use the concept DOI
`10.5281/zenodo.20664708`.

Machine-readable metadata is available in [CITATION.cff](CITATION.cff).

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Funding

I am grateful for the financial support offered by the [TeX Users
Group](https://tug.org/) through the [TeX Development
Fund](https://tug.org/tc/devfund/).

## License

[MIT](LICENSE)
