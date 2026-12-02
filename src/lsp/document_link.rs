//! Link literal file arguments to existing files. The links include source
//! loads, packages and classes, bibliographies, and graphics. A `subfiles`
//! declaration also links the parent document named in its option.
//!
//! Project files take precedence over installed TEXMF files. Comma-separated
//! arguments get one link per name so each name underlines independently.

use std::path::{Path, PathBuf};

use rowan::{TextRange, TextSize};

use super::file_reference::file_references;
use crate::project::package::dtx_source_of;
use crate::project::texmf::TexmfIndex;
use crate::syntax::SyntaxNode;

/// A link before its byte range and path are converted to LSP types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkTarget {
    pub range: TextRange,
    pub target: PathBuf,
}

/// Collect links relative to the source file's directory. An empty
/// `TexmfIndex` restricts resolution to local files.
pub(crate) fn document_links(
    root: &SyntaxNode,
    base_dir: Option<&Path>,
    texmf: &TexmfIndex,
) -> Vec<LinkTarget> {
    file_references(root)
        .into_iter()
        .filter_map(|reference| {
            let target = reference.resolve(base_dir, texmf, true)?;
            Some(LinkTarget {
                range: reference.link_range,
                target,
            })
        })
        .collect()
}

/// Try candidates in loader order. For `.sty` and `.cls`, also try the
/// `.dtx` source from which the file may be generated. Only a bare name
/// can fall back to the installed TEXMF tree.
pub(super) fn resolve_existing(
    mut candidates: Vec<PathBuf>,
    dtx: bool,
    base_dir: Option<&Path>,
    texmf: &TexmfIndex,
) -> Option<PathBuf> {
    if dtx {
        // Fall back to the `.dtx` a `.sty`/`.cls` would be generated from.
        let dtx_of: Vec<PathBuf> = candidates.iter().filter_map(|c| dtx_source_of(c)).collect();
        candidates.extend(dtx_of);
    }
    let local = candidates.iter().find_map(|candidate| {
        let resolved = match base_dir {
            Some(dir) if candidate.is_relative() => dir.join(candidate),
            _ => candidate.clone(),
        };
        resolved.is_file().then_some(resolved)
    });
    local.or_else(|| {
        candidates
            .iter()
            .find_map(|candidate| resolve_in_texmf(candidate, texmf))
    })
}

fn resolve_in_texmf(raw: &Path, texmf: &TexmfIndex) -> Option<PathBuf> {
    if texmf.is_empty() {
        return None;
    }
    // Reject anything carrying a directory: only bare names live in the tree by name.
    if raw.parent().is_some_and(|p| !p.as_os_str().is_empty()) {
        return None;
    }
    let stem = raw.file_stem()?.to_str()?;
    let extension = raw.extension()?.to_str()?;
    texmf.resolve(stem, &[extension]).map(Path::to_path_buf)
}

/// Split a group into nonempty comma-separated names and their byte ranges.
/// Hover uses the same ranges to pick the name under the cursor.
pub(super) fn comma_spans(inner: &str, inner_range: TextRange) -> Vec<(&str, TextRange)> {
    let base = inner_range.start();
    let mut out = Vec::new();
    let mut seg_off = 0usize;
    for segment in inner.split(',') {
        let name = segment.trim();
        if !name.is_empty() {
            let lo = segment.len() - segment.trim_start().len();
            let start = base + TextSize::from((seg_off + lo) as u32);
            let end = start + TextSize::from(name.len() as u32);
            out.push((name, TextRange::new(start, end)));
        }
        seg_off += segment.len() + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn links(src: &str, base_dir: &Path) -> Vec<LinkTarget> {
        links_with_texmf(src, base_dir, &TexmfIndex::default())
    }

    fn links_with_texmf(src: &str, base_dir: &Path, texmf: &TexmfIndex) -> Vec<LinkTarget> {
        let root = SyntaxNode::new_root(parse(src).green);
        document_links(&root, Some(base_dir), texmf)
    }

    fn underlined<'a>(src: &'a str, link: &LinkTarget) -> &'a str {
        &src[link.range]
    }

    #[test]
    fn input_links_only_when_the_tex_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("chap1.tex"), "").unwrap();

        let src = "\\input{chap1}\n\\input{missing}\n";
        let got = links(src, dir.path());
        assert_eq!(got.len(), 1);
        assert_eq!(underlined(src, &got[0]), "chap1");
        assert_eq!(got[0].target, dir.path().join("chap1.tex"));
    }

    #[test]
    fn input_loaders_try_tex_before_another_suffix() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.ltx"), "").unwrap();
        std::fs::write(dir.path().join("notes.ltx.tex"), "shadow").unwrap();

        for command in [
            "input",
            "subfile",
            "loadglsentries",
            "import{}",
            "subimport{}",
        ] {
            let src = format!("\\{command}{{notes.ltx}}\n");
            let got = links(&src, dir.path());
            assert_eq!(got.len(), 1, "{command}");
            assert_eq!(got[0].target, dir.path().join("notes.ltx.tex"), "{command}");
        }
    }

    #[test]
    fn include_loaders_require_a_tex_suffix() {
        for command in ["include", "includeonly", "subfileinclude"] {
            for name in [
                "notes",
                "notes.sty",
                "notes.tex",
                "notes.tex.tex",
                "notes.TEX",
            ] {
                let dir = tempfile::tempdir().unwrap();
                let filename = format!("{}.tex", name.strip_suffix(".tex").unwrap_or(name));
                let target = dir.path().join(filename);
                std::fs::write(dir.path().join(name), "shadow").unwrap();
                std::fs::write(&target, "source").unwrap();
                let src = format!("\\{command}{{{name}}}\n");
                let got = links(&src, dir.path());
                assert_eq!(got.len(), 1, "{src}");
                assert_eq!(got[0].target, target, "{src}");
                assert_eq!(underlined(&src, &got[0]), name);

                std::fs::remove_file(target).unwrap();
                assert!(links(&src, dir.path()).is_empty(), "{src}");
            }
        }
    }

    #[test]
    fn usepackage_list_links_each_local_sty_separately() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mypkg.sty"), "").unwrap();
        // `amsmath` is a system package with no local file: no link.

        let src = "\\usepackage{mypkg,amsmath}\n";
        let got = links(src, dir.path());
        assert_eq!(got.len(), 1);
        assert_eq!(underlined(src, &got[0]), "mypkg");
        assert_eq!(got[0].target, dir.path().join("mypkg.sty"));
    }

    #[test]
    fn file_links_apply_loader_space_rules_without_changing_ranges() {
        for (command, extension, filename) in [
            ("usepackage", "sty", "local"),
            ("RequirePackage", "sty", "local"),
            ("bibliography", "bib", "local"),
            ("addbibresource", "bib", "lo cal"),
            ("documentclass", "cls", "lo cal"),
            ("LoadClass", "cls", "lo cal"),
            ("LoadClassWithOptions", "cls", "lo cal"),
            ("input", "tex", "lo cal"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            for name in ["local", "lo cal"] {
                std::fs::write(dir.path().join(format!("{name}.{extension}")), "").unwrap();
            }
            let src = format!("\\{command}{{lo cal}}\n");
            let got = links(&src, dir.path());
            assert_eq!(got.len(), 1, "{command}");
            assert_eq!(underlined(&src, &got[0]), "lo cal", "{command}");
            assert_eq!(
                got[0].target,
                dir.path().join(format!("{filename}.{extension}")),
                "{command}"
            );
        }
    }

    #[test]
    fn documentclass_falls_back_to_dtx() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("myclass.dtx"), "").unwrap();

        let src = "\\documentclass{myclass}\n";
        let got = links(src, dir.path());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].target, dir.path().join("myclass.dtx"));
    }

    #[test]
    fn subfiles_class_option_links_the_parent_document() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.tex"), "").unwrap();

        let src = "\\documentclass[main.tex]{subfiles}\n";
        let got = links(src, dir.path());
        // The class itself has no local `subfiles.cls`, so the parent is the
        // only link.
        assert_eq!(got.len(), 1);
        assert_eq!(underlined(src, &got[0]), "main.tex");
        assert_eq!(got[0].target, dir.path().join("main.tex"));
    }

    #[test]
    fn ordinary_class_options_are_never_links() {
        let dir = tempfile::tempdir().unwrap();
        // A file named after an option would be the trap the class-name gate exists
        // to avoid.
        std::fs::write(dir.path().join("a4paper.tex"), "").unwrap();

        let got = links("\\documentclass[a4paper]{article}\n", dir.path());
        assert!(got.is_empty(), "got links: {got:?}");
    }

    #[test]
    fn subfileinclude_links_like_subfile() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("one.tex"), "").unwrap();

        let got = links("\\subfileinclude{one}\n", dir.path());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].target, dir.path().join("one.tex"));
    }

    #[test]
    fn bibliography_defaults_bib_extension() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("refs.bib"), "").unwrap();

        let src = "\\bibliography{refs}\n\\addbibresource{refs.bib}\n";
        let got = links(src, dir.path());
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|l| l.target == dir.path().join("refs.bib")));
    }

    #[test]
    fn includegraphics_guesses_the_first_existing_extension() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("fig.png"), "").unwrap();

        let src = "\\includegraphics{fig}\n";
        let got = links(src, dir.path());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].target, dir.path().join("fig.png"));
    }

    #[test]
    fn import_joins_dir_and_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/part.tex"), "").unwrap();

        let src = "\\import{sub}{part}\n";
        let got = links(src, dir.path());
        assert_eq!(got.len(), 1);
        // The link underlines only the `{file}` argument.
        assert_eq!(underlined(src, &got[0]), "part");
        assert_eq!(got[0].target, dir.path().join("sub/part.tex"));
    }

    #[test]
    fn nested_macro_argument_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let src = "\\input{\\foo}\n";
        assert!(links(src, dir.path()).is_empty());
    }

    #[test]
    fn system_package_resolves_through_the_texmf_index() {
        // No local `amsmath.sty`, but the installed tree has one: the load links to it.
        let base = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        let installed = tree.path().join("tex/latex/amsmath/amsmath.sty");
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        std::fs::write(&installed, "").unwrap();
        let texmf = TexmfIndex::build_from_roots(&[tree.path().to_path_buf()]);

        let src = "\\usepackage{amsmath}\n";
        assert!(links(src, base.path()).is_empty());
        let got = links_with_texmf(src, base.path(), &texmf);
        assert_eq!(got.len(), 1);
        assert_eq!(underlined(src, &got[0]), "amsmath");
        assert_eq!(got[0].target, installed);
    }

    #[test]
    fn local_package_wins_over_the_texmf_index() {
        // A project-local `mypkg.sty` resolves locally even when the tree also has one;
        // the `base_dir` hit is returned before the TEXMF fallback is consulted.
        let base = tempfile::tempdir().unwrap();
        std::fs::write(base.path().join("mypkg.sty"), "").unwrap();
        let tree = tempfile::tempdir().unwrap();
        let installed = tree.path().join("tex/latex/mypkg/mypkg.sty");
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        std::fs::write(&installed, "").unwrap();
        let texmf = TexmfIndex::build_from_roots(&[tree.path().to_path_buf()]);

        let got = links_with_texmf("\\usepackage{mypkg}\n", base.path(), &texmf);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].target, base.path().join("mypkg.sty"));
    }

    #[test]
    fn import_directory_prevents_a_bare_name_texmf_fallback() {
        let base = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        let installed = tree.path().join("tex/latex/pkg/shared.sty");
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        std::fs::write(&installed, "").unwrap();
        let texmf = TexmfIndex::build_from_roots(&[tree.path().to_path_buf()]);
        assert!(links_with_texmf("\\import{local/}{shared.sty}\n", base.path(), &texmf).is_empty());
    }
}
