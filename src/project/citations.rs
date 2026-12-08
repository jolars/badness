//! Cross-file citation resolution: union the cite keys reachable from each `.tex`
//! file's namespace (via its `\bibliography`/`\addbibresource` resources) so a
//! `\cite{key}` can be checked against the whole bibliography.
//!
//! The citation analog of [`crate::project::labels`]. Namespaces are the same
//! document scopes from the include graph, but the "definitions"
//! are cite keys gathered from the `.bib` files each component's members
//! reference, not `\label`s. [`ResolvedCitations::build`] is the **pure** algorithm
//! the CLI calls directly.
//!
//! A namespace is **closed** for citations only when its include graph is closed
//! *and* every bibliography resource resolves to an analyzed `.bib` file - else a
//! `\cite` key we cannot see might still be defined. `undefined-citation` fires
//! only in a closed, rooted namespace with no `\nocite{*}` wildcard, mirroring
//! `undefined-ref`'s gate.
//!

use super::scopes::{DocumentScopes, TrackedDocumentScope, TrackedDocumentScopes, document_scopes};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use smol_str::SmolStr;

use crate::bib::semantic::Model as BibModel;
use crate::file_discovery::FileKind;
use crate::incremental::{
    BibliographyAliasesInput, IncrementalDb, QueryKind, QueryLogEntry, SourceFile, file_cite_facts,
    file_cite_names,
};
use crate::project::graph::{IncludeGraph, workspace_project};
use crate::project::include::BibTarget;

/// The distinct cite keys defined in a `.bib` `model`, sorted and deduped - the
/// per-file cite-key input to [`ResolvedCitations::build`]. Shared by the CLI
/// (one-shot, non-salsa) and the [`crate::incremental::file_cite_names`] firewall
/// so both feed identical data into the resolver. Kept raw (not lowercased);
/// [`ResolvedCitations::build`] folds case when it indexes the keys.
pub fn document_cite_names(model: &BibModel) -> Vec<SmolStr> {
    let mut names: Vec<SmolStr> = model.entries().iter().map(|e| e.key.clone()).collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Per-`.tex`-file facts feeding [`ResolvedCitations::build`]: the file's
/// bibliography resource targets, whether it has a `\nocite{*}` wildcard, and
/// whether it is a document root.
#[derive(Debug, Clone)]
pub struct CiteFileFacts {
    pub path: PathBuf,
    pub bib_targets: Vec<BibTarget>,
    pub nocite_all: bool,
    pub is_document_root: bool,
}

/// Bibliography resources within one document scope, independent of their keys.
#[derive(Debug, Default, PartialEq, Eq, salsa::SalsaValue)]
struct Bibliographies {
    paths: Vec<PathBuf>,
    closed: bool,
    wildcard: bool,
}

impl Bibliographies {
    fn add<'a>(
        &mut self,
        targets: &[BibTarget],
        nocite_all: bool,
        mut resolve: impl FnMut(&Path) -> Option<&'a Path>,
    ) {
        self.wildcard |= nocite_all;
        for target in targets {
            if let BibTarget::Path(path) = target
                && let Some(path) = resolve(path)
            {
                self.paths.push(path.to_path_buf());
            } else {
                // A dynamic or unanalyzed resource may define more keys.
                self.closed = false;
            }
        }
    }

    fn sort_paths(&mut self) {
        self.paths.sort_unstable();
        self.paths.dedup();
    }
}

fn citation_keys<'a>(keys: impl Iterator<Item = &'a SmolStr>) -> HashSet<SmolStr> {
    keys.map(|key| SmolStr::from(key.to_lowercase())).collect()
}

fn bibliography_scopes<'a>(
    resources: impl Iterator<Item = &'a Bibliographies>,
) -> HashMap<PathBuf, Vec<usize>> {
    let mut scopes = HashMap::<_, Vec<usize>>::new();
    for (id, resource) in resources.enumerate() {
        for path in &resource.paths {
            scopes.entry(path.clone()).or_default().push(id);
        }
    }
    scopes
}

#[derive(Debug, Default)]
struct Component {
    keys: HashSet<SmolStr>,
    resources: Bibliographies,
}

/// Cross-file citation facts for one-shot linting.
#[derive(Debug, Default)]
pub struct ResolvedCitations {
    pub scopes: Arc<DocumentScopes>,
    components: Vec<Component>,
    citing_scopes: OnceLock<HashMap<PathBuf, Vec<usize>>>,
}

impl ResolvedCitations {
    /// Resolve citations for the supplied LaTeX files and bibliography keys.
    pub fn build(
        files: &[CiteFileFacts],
        graph: &IncludeGraph,
        bib_keys: &HashMap<PathBuf, Vec<SmolStr>>,
    ) -> Self {
        Self::build_with_aliases(files, graph, bib_keys, &HashMap::new())
    }

    /// Resolve citations with an explicit mapping from written resource paths to
    /// the actual files found through BibTeX's search path.
    pub fn build_with_aliases(
        files: &[CiteFileFacts],
        graph: &IncludeGraph,
        bib_keys: &HashMap<PathBuf, Vec<SmolStr>>,
        bib_aliases: &HashMap<PathBuf, PathBuf>,
    ) -> Self {
        Self::build_in_scopes(
            files,
            bib_keys,
            bib_aliases,
            DocumentScopes::build(
                graph,
                files
                    .iter()
                    .map(|fact| (fact.path.as_path(), fact.is_document_root)),
            ),
        )
    }

    pub fn build_in_scopes(
        files: &[CiteFileFacts],
        bib_keys: &HashMap<PathBuf, Vec<SmolStr>>,
        bib_aliases: &HashMap<PathBuf, PathBuf>,
        scopes: Arc<DocumentScopes>,
    ) -> Self {
        let mut components: Vec<_> = scopes
            .scopes
            .iter()
            .map(|scope| Component {
                resources: Bibliographies {
                    closed: scope.closed,
                    ..Bibliographies::default()
                },
                ..Component::default()
            })
            .collect();
        for facts in files {
            for &id in scopes.containing(&facts.path) {
                components[id]
                    .resources
                    .add(&facts.bib_targets, facts.nocite_all, |path| {
                        bib_keys
                            .get_key_value(path)
                            .or_else(|| bib_keys.get_key_value(bib_aliases.get(path)?))
                            .map(|(path, _)| path.as_path())
                    });
            }
        }
        for component in &mut components {
            component.resources.sort_paths();
            component.keys = citation_keys(
                component
                    .resources
                    .paths
                    .iter()
                    .flat_map(|path| &bib_keys[path]),
            );
        }
        Self {
            scopes,
            components,
            citing_scopes: OnceLock::new(),
        }
    }
}

impl CitationResolution for ResolvedCitations {
    fn scopes(&self) -> &Arc<DocumentScopes> {
        &self.scopes
    }

    fn bib_paths_in(&self, id: usize) -> &[PathBuf] {
        &self.components[id].resources.paths
    }

    fn bib_scopes(&self, bib_path: &Path) -> &[usize] {
        self.citing_scopes
            .get_or_init(|| bibliography_scopes(self.components.iter().map(|comp| &comp.resources)))
            .get(bib_path)
            .map_or(&[], Vec::as_slice)
    }

    fn contains_folded_key(&self, id: usize, key: &str) -> bool {
        self.components[id].keys.contains(key)
    }

    fn is_scope_closed(&self, id: usize) -> bool {
        self.components[id].resources.closed
    }

    fn wildcard_in(&self, id: usize) -> bool {
        self.components[id].resources.wildcard
    }
}

/// Cross-file citation facts shared by the batch and incremental resolvers.
pub trait CitationResolution {
    fn scopes(&self) -> &Arc<DocumentScopes>;
    fn bib_paths_in(&self, id: usize) -> &[PathBuf];
    fn bib_scopes(&self, bib_path: &Path) -> &[usize];
    fn contains_folded_key(&self, id: usize, key: &str) -> bool;
    fn is_scope_closed(&self, id: usize) -> bool;
    fn wildcard_in(&self, id: usize) -> bool;

    fn bib_definers(&self, file: &Path) -> Vec<PathBuf> {
        self.scopes()
            .containing(file)
            .iter()
            .flat_map(|&id| self.bib_paths_in(id))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect()
    }

    fn namespace_members(&self, file: &Path) -> Vec<&Path> {
        let scopes = self.scopes();
        scopes.members(scopes.containing(file).iter().copied())
    }

    fn bib_citers(&self, bib_path: &Path) -> Vec<&Path> {
        self.scopes()
            .members(self.bib_scopes(bib_path).iter().copied())
    }

    fn is_defined(&self, file: &Path, key: &str) -> bool {
        let key = key.to_lowercase();
        self.scopes()
            .containing(file)
            .iter()
            .any(|&id| self.contains_folded_key(id, &key))
    }

    fn is_closed(&self, file: &Path) -> bool {
        let ids = self.scopes().containing(file);
        !ids.is_empty() && ids.iter().all(|&id| self.is_scope_closed(id))
    }

    fn is_root_component(&self, file: &Path) -> bool {
        let scopes = self.scopes();
        scopes
            .containing(file)
            .iter()
            .any(|&id| scopes.scopes[id].root.is_some())
    }

    fn has_wildcard_nocite(&self, file: &Path) -> bool {
        self.scopes()
            .containing(file)
            .iter()
            .any(|&id| self.wildcard_in(id))
    }
}

struct ScopedCitations<'db> {
    db: &'db dyn IncrementalDb,
    scopes: &'db TrackedDocumentScopes<'db>,
}

impl ScopedCitations<'_> {
    fn bibliographies(&self, id: usize) -> &Bibliographies {
        &scope_bibliographies(self.db, self.scopes.inputs[id]).resources
    }
}

impl CitationResolution for ScopedCitations<'_> {
    fn scopes(&self) -> &Arc<DocumentScopes> {
        &self.scopes.scopes
    }

    fn bib_paths_in(&self, id: usize) -> &[PathBuf] {
        &self.bibliographies(id).paths
    }

    fn bib_scopes(&self, bib_path: &Path) -> &[usize] {
        citing_scopes(self.db)
            .get(bib_path)
            .map_or(&[], Vec::as_slice)
    }

    fn contains_folded_key(&self, id: usize, key: &str) -> bool {
        scope_citation_keys(self.db, self.scopes.inputs[id]).contains(key)
    }

    fn is_scope_closed(&self, id: usize) -> bool {
        self.bibliographies(id).closed
    }

    fn wildcard_in(&self, id: usize) -> bool {
        self.bibliographies(id).wildcard
    }
}

pub fn resolved_citations(db: &dyn IncrementalDb) -> impl CitationResolution + '_ {
    ScopedCitations {
        db,
        scopes: document_scopes(db),
    }
}

#[derive(PartialEq, Eq, salsa::SalsaValue)]
struct ScopedBibliographies {
    resources: Bibliographies,
    files: Vec<SourceFile>,
}

/// Resolve analyzed bibliography paths independently of their cite-key sets.
#[salsa::tracked(returns(ref))]
fn scope_bibliographies<'db>(
    db: &'db dyn IncrementalDb,
    scope: TrackedDocumentScope<'db>,
) -> ScopedBibliographies {
    let project = workspace_project(db);
    let aliases = BibliographyAliasesInput::get(db).aliases(db);
    let bibliography = |path: &Path| {
        project
            .member(path)
            .filter(|member| member.kind == FileKind::Bib)
    };
    let mut resources = Bibliographies {
        closed: scope.closed(db),
        ..Bibliographies::default()
    };
    for &file in scope.files(db) {
        let facts = file_cite_facts(db, file);
        resources.add(&facts.bib_targets, facts.nocite_all, |path| {
            bibliography(path)
                .or_else(|| {
                    let index = aliases
                        .binary_search_by(|(from, _)| from.as_path().cmp(path))
                        .ok()?;
                    bibliography(&aliases[index].1)
                })
                .map(|member| member.path.as_path())
        });
    }
    resources.sort_paths();
    let files = resources
        .paths
        .iter()
        .map(|path| bibliography(path).expect("analyzed bibliography").file)
        .collect();
    ScopedBibliographies { resources, files }
}

/// Build keys for the bibliographies that this scope actually reaches.
#[salsa::tracked(returns(ref), no_eq, unsafe(non_salsa_values))]
fn scope_citation_keys<'db>(
    db: &'db dyn IncrementalDb,
    scope: TrackedDocumentScope<'db>,
) -> HashSet<SmolStr> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::ResolvedCitations,
        file: Some(scope.anchor(db)),
    });
    let files = &scope_bibliographies(db, scope).files;
    citation_keys(files.iter().flat_map(|&file| file_cite_names(db, file)))
}

/// Reverse resource edges for operations that start at a bibliography entry.
#[salsa::tracked(returns(ref))]
fn citing_scopes(db: &dyn IncrementalDb) -> HashMap<PathBuf, Vec<usize>> {
    bibliography_scopes(
        document_scopes(db)
            .inputs
            .iter()
            .map(|&scope| &scope_bibliographies(db, scope).resources),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::graph::FileFacts;
    use crate::project::include::{IncludeEdgeKey, IncludeKind, IncludeTarget};

    fn graph(files: &[(&str, &[(IncludeKind, &str)])]) -> IncludeGraph {
        let facts: Vec<FileFacts> = files
            .iter()
            .map(|(path, edges)| FileFacts {
                path: PathBuf::from(path),
                include_edges: edges
                    .iter()
                    .map(|(kind, target)| IncludeEdgeKey {
                        kind: *kind,
                        target: IncludeTarget::Path(PathBuf::from(target)),
                    })
                    .collect(),
            })
            .collect();
        IncludeGraph::build(&facts, None)
    }

    fn keys(list: &[&str]) -> Vec<SmolStr> {
        list.iter().map(SmolStr::new).collect()
    }

    fn facts(path: &str, bib: &[&str], root: bool) -> CiteFileFacts {
        CiteFileFacts {
            path: PathBuf::from(path),
            bib_targets: bib
                .iter()
                .map(|b| BibTarget::Path(PathBuf::from(b)))
                .collect(),
            nocite_all: false,
            is_document_root: root,
        }
    }

    #[test]
    fn key_in_referenced_bib_is_defined() {
        let g = graph(&[("/p/main.tex", &[])]);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/p/refs.bib"), keys(&["knuth1984"]));
        let r = ResolvedCitations::build(&[facts("/p/main.tex", &["/p/refs.bib"], true)], &g, &bib);

        assert!(r.is_defined(Path::new("/p/main.tex"), "knuth1984"));
        // Case-insensitive.
        assert!(r.is_defined(Path::new("/p/main.tex"), "Knuth1984"));
        assert!(!r.is_defined(Path::new("/p/main.tex"), "missing"));
        assert!(r.is_closed(Path::new("/p/main.tex")));
        assert!(r.is_root_component(Path::new("/p/main.tex")));
    }

    #[test]
    fn keys_union_across_included_files() {
        let g = graph(&[
            ("/p/main.tex", &[(IncludeKind::Input, "/p/chap.tex")]),
            ("/p/chap.tex", &[]),
        ]);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/p/a.bib"), keys(&["alpha"]));
        bib.insert(PathBuf::from("/p/b.bib"), keys(&["beta"]));
        let r = ResolvedCitations::build(
            &[
                facts("/p/main.tex", &["/p/a.bib"], true),
                facts("/p/chap.tex", &["/p/b.bib"], false),
            ],
            &g,
            &bib,
        );
        // Both files share one namespace, so both bibs' keys are visible from each.
        assert!(r.is_defined(Path::new("/p/chap.tex"), "alpha"));
        assert!(r.is_defined(Path::new("/p/main.tex"), "beta"));
    }

    #[test]
    fn unanalyzed_bib_opens_the_component() {
        let g = graph(&[("/p/main.tex", &[])]);
        let bib = HashMap::new(); // refs.bib not analyzed
        let r = ResolvedCitations::build(&[facts("/p/main.tex", &["/p/refs.bib"], true)], &g, &bib);
        assert!(!r.is_closed(Path::new("/p/main.tex")));
    }

    #[test]
    fn search_path_alias_uses_the_actual_bibliography() {
        let g = graph(&[("/p/main.tex", &[])]);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/shared/refs.bib"), keys(&["knuth1984"]));
        let aliases = HashMap::from([(
            PathBuf::from("/p/refs.bib"),
            PathBuf::from("/shared/refs.bib"),
        )]);

        let r = ResolvedCitations::build_with_aliases(
            &[facts("/p/main.tex", &["/p/refs.bib"], true)],
            &g,
            &bib,
            &aliases,
        );

        assert!(r.is_defined(Path::new("/p/main.tex"), "knuth1984"));
        assert!(r.is_closed(Path::new("/p/main.tex")));
        assert_eq!(
            r.bib_definers(Path::new("/p/main.tex")),
            &[PathBuf::from("/shared/refs.bib")]
        );
    }

    #[test]
    fn dynamic_bib_target_opens_the_component() {
        let g = graph(&[("/p/main.tex", &[])]);
        let r = ResolvedCitations::build(
            &[CiteFileFacts {
                path: PathBuf::from("/p/main.tex"),
                bib_targets: vec![BibTarget::Dynamic],
                nocite_all: false,
                is_document_root: true,
            }],
            &g,
            &HashMap::new(),
        );
        assert!(!r.is_closed(Path::new("/p/main.tex")));
    }

    #[test]
    fn dynamic_tex_include_opens_the_component() {
        let facts_list = vec![FileFacts {
            path: PathBuf::from("/p/main.tex"),
            include_edges: vec![IncludeEdgeKey {
                kind: IncludeKind::Input,
                target: IncludeTarget::Dynamic,
            }],
        }];
        let g = IncludeGraph::build(&facts_list, None);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/p/refs.bib"), keys(&["k"]));
        let r = ResolvedCitations::build(&[facts("/p/main.tex", &["/p/refs.bib"], true)], &g, &bib);
        assert!(!r.is_closed(Path::new("/p/main.tex")));
    }

    #[test]
    fn bib_definers_are_namespace_scoped() {
        // Two disjoint projects: main1 -> a.bib, main2 -> b.bib (no include edge
        // between them). Each file sees only its own component's analyzed bib.
        let g = graph(&[("/p/main1.tex", &[]), ("/p/main2.tex", &[])]);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/p/a.bib"), keys(&["alpha"]));
        bib.insert(PathBuf::from("/p/b.bib"), keys(&["beta"]));
        let r = ResolvedCitations::build(
            &[
                facts("/p/main1.tex", &["/p/a.bib"], true),
                facts("/p/main2.tex", &["/p/b.bib"], true),
            ],
            &g,
            &bib,
        );
        assert_eq!(
            r.bib_definers(Path::new("/p/main1.tex")),
            &[PathBuf::from("/p/a.bib")]
        );
        // b.bib lives in the other component and is not returned for main1.
        assert_eq!(
            r.bib_definers(Path::new("/p/main2.tex")),
            &[PathBuf::from("/p/b.bib")]
        );
        // An unknown file has no namespace, so no definers.
        assert!(r.bib_definers(Path::new("/p/none.tex")).is_empty());
    }

    #[test]
    fn namespace_members_and_bib_citers_scope_to_the_component() {
        // Two disjoint projects share `common.bib`; sharing a bibliography does not
        // merge their include components.
        let g = graph(&[
            ("/p/main1.tex", &[(IncludeKind::Input, "/p/chap1.tex")]),
            ("/p/chap1.tex", &[]),
            ("/p/main2.tex", &[]),
        ]);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/p/common.bib"), keys(&["k"]));
        let r = ResolvedCitations::build(
            &[
                facts("/p/main1.tex", &["/p/common.bib"], true),
                facts("/p/chap1.tex", &[], false),
                facts("/p/main2.tex", &["/p/common.bib"], true),
            ],
            &g,
            &bib,
        );
        // The first project's namespace is its two LaTeX members (the `.bib` is not
        // keyed in `component_of`).
        assert_eq!(
            r.namespace_members(Path::new("/p/chap1.tex")),
            &[Path::new("/p/chap1.tex"), Path::new("/p/main1.tex")]
        );
        assert_eq!(
            r.namespace_members(Path::new("/p/main2.tex")),
            &[Path::new("/p/main2.tex")]
        );
        // The shared bib is cited from both independent documents, so its citers
        // union the LaTeX members of every component referencing it.
        assert_eq!(
            r.bib_citers(Path::new("/p/common.bib")),
            &[
                Path::new("/p/chap1.tex"),
                Path::new("/p/main1.tex"),
                Path::new("/p/main2.tex"),
            ]
        );
        assert!(r.bib_citers(Path::new("/p/unknown.bib")).is_empty());
        assert!(r.namespace_members(Path::new("/p/none.tex")).is_empty());
    }

    #[test]
    fn bib_definers_only_lists_analyzed_bibs() {
        // A resolved bib plus a never-analyzed one: only the analyzed path has a
        // location to jump to, so only it is a definer (and the component is open).
        let g = graph(&[("/p/main.tex", &[])]);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/p/a.bib"), keys(&["alpha"]));
        let r = ResolvedCitations::build(
            &[facts("/p/main.tex", &["/p/a.bib", "/p/missing.bib"], true)],
            &g,
            &bib,
        );
        assert_eq!(
            r.bib_definers(Path::new("/p/main.tex")),
            &[PathBuf::from("/p/a.bib")]
        );
        assert!(!r.is_closed(Path::new("/p/main.tex")));
    }

    #[test]
    fn rootless_and_wildcard_flags() {
        let g = graph(&[("/p/frag.tex", &[])]);
        let mut bib = HashMap::new();
        bib.insert(PathBuf::from("/p/refs.bib"), keys(&["k"]));
        let r =
            ResolvedCitations::build(&[facts("/p/frag.tex", &["/p/refs.bib"], false)], &g, &bib);
        assert!(!r.is_root_component(Path::new("/p/frag.tex")));

        let with_wildcard = ResolvedCitations::build(
            &[CiteFileFacts {
                path: PathBuf::from("/p/main.tex"),
                bib_targets: vec![BibTarget::Path(PathBuf::from("/p/refs.bib"))],
                nocite_all: true,
                is_document_root: true,
            }],
            &graph(&[("/p/main.tex", &[])]),
            &bib,
        );
        assert!(with_wildcard.has_wildcard_nocite(Path::new("/p/main.tex")));
    }
}
