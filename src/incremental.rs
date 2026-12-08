//! Incremental parsing and project analysis backed by Salsa.
//!
//! Cache the shareable green tree so each reader can create its own syntax
//! cursor. Rowan syntax cursors cannot be sent between threads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use salsa::Setter;
use smol_str::SmolStr;

use crate::bib::semantic::Model as BibModel;
use crate::bib::syntax::SyntaxNode as BibSyntaxNode;
use crate::declarations::ResolvedDeclarations;
use crate::file_discovery::file_kind_or_tex;
use crate::parser::{
    Edit, LexConfig, ParseCtx, ReparseBase, ReparseTier, SyntaxError,
    parse_with_declarations_resolved, reparse_edits,
};
use crate::project::citations::document_cite_names;
use crate::project::labels::{document_glossary_keys, document_label_names, document_ref_names};
use crate::project::options::resolved_package_options;
use crate::project::{
    BibTarget, IncludeEdgeKey, PackageEdgeKey, PackageOptionFacts, ProjectMember,
    ResolvedCitations, ResolvedLabels, ResolvedPackageOptions, collect_bib_resource_targets,
    collect_include_edge_keys, collect_package_edge_keys, package_graph, package_option_facts,
    resolved_citations, resolved_labels, workspace_project,
};
use crate::semantic::expl3::{
    mode::ModeIndex as Expl3ModeIndex,
    symbols::{self as expl3_symbols, Symbol as Expl3Symbol},
};
use crate::semantic::{
    DocAssociation, SemanticModel, SignatureDb, doc_associations as build_doc_associations,
    scan_definitions,
};
use crate::syntax::SyntaxNode;
use crate::text::{PositionEncoding, TextBuffer};

#[salsa::input]
pub struct SourceFile {
    /// The path is immutable and has HIGH durability, so text edits do not
    /// invalidate path-only queries. In-memory files get unique paths so they
    /// can share the same query machinery.
    #[returns(ref)]
    pub path: PathBuf,
    /// Share text between the editor buffer, queued jobs, and the database.
    /// Readers can usually check staleness by pointer before comparing bytes.
    #[returns(ref)]
    pub text: Arc<str>,
    /// The file's effective project declarations. Empty blocks share the default.
    #[returns(ref)]
    pub declarations: Option<Arc<ResolvedDeclarations>>,
}

/// The explicit workspace membership as a salsa singleton input.
///
/// Paths live on the immutable [`SourceFile`] inputs, so the file handles are
/// sufficient to derive the complete, canonically ordered [`ProjectMember`]
/// snapshot. Membership changes much less often than buffer text and is always
/// written at [`Durability::MEDIUM`](salsa::Durability::MEDIUM), preserving the
/// per-file firewalls across ordinary edits.
#[salsa::input(singleton)]
pub struct ProjectFiles {
    #[returns(ref)]
    pub files: Vec<SourceFile>,
}

/// Bibliography paths as written by documents mapped to the real files found
/// through BibTeX's external search path. The filesystem-owning CLI/LSP layer
/// publishes these aliases explicitly so citation queries never read ambient
/// environment or filesystem state.
#[salsa::input(singleton)]
pub struct BibliographyAliasesInput {
    #[returns(ref)]
    pub aliases: Vec<(PathBuf, PathBuf)>,
}

/// Project the environment declarations into an Eq query. If the
/// environment declarations are unchanged, Salsa keeps downstream parses and
/// their reparse bases valid even when command aliases change.
#[salsa::tracked(returns(ref))]
fn parse_declarations(
    db: &dyn IncrementalDb,
    file: SourceFile,
) -> Option<Box<ResolvedDeclarations>> {
    let declared = file.declarations(db).as_ref()?.parse_tier();
    (!declared.is_empty()).then(|| Box::new(declared))
}

/// Project command aliases separately so environment declarations do not
/// directly invalidate the semantic model. The model still rebuilds if its
/// syntax tree changes.
#[salsa::tracked(returns(ref))]
fn semantic_declarations(
    db: &dyn IncrementalDb,
    file: SourceFile,
) -> Option<Box<ResolvedDeclarations>> {
    let declared = file.declarations(db).as_ref()?.semantic_tier();
    (!declared.is_empty()).then(|| Box::new(declared))
}

fn empty_declarations() -> &'static ResolvedDeclarations {
    static EMPTY: OnceLock<ResolvedDeclarations> = OnceLock::new();
    EMPTY.get_or_init(ResolvedDeclarations::default)
}

fn declarations(db: &dyn IncrementalDb, file: SourceFile) -> &ResolvedDeclarations {
    file.declarations(db)
        .as_deref()
        .unwrap_or_else(|| empty_declarations())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryKind {
    ParsedDocument,
    /// A file's text paired with its lazily initialized position index.
    FileBuffer,
    /// A file's per-file label/reference model ([`semantic_model`]).
    SemanticModel,
    /// A file's scanned `\newcommand`/`\newenvironment`/xparse signatures
    /// ([`document_signatures`]).
    DocumentSignatures,
    DocumentExpl3Symbols,
    ScopeExpl3Symbols,
    DocumentExpl3Modes,
    /// Associations between a `.dtx` file's documentation and code ([`doc_associations`]).
    DocAssociations,
    /// A file's range-free inclusion edges ([`include_edges`]).
    IncludeEdges,
    /// A file's range-free package/class load edges ([`package_edges`]).
    PackageEdges,
    /// A file's sorted, distinct label-name set ([`file_labels`]) -- the firewall
    /// the cross-file label resolver consumes.
    FileLabels,
    /// A file's sorted, distinct `\ref`-key set ([`file_refs`]) -- the reference
    /// firewall the cross-file label resolver consumes for `unreferenced-label`.
    FileRefs,
    /// A file's sorted, distinct glossary/acronym key set
    /// ([`file_glossary_keys`]) -- the firewall glossary key completion consumes.
    FileGlossaryKeys,
    /// Whether a file is a document root ([`file_is_document_root`]).
    FileIsDocumentRoot,
    /// The cross-file inclusion graph ([`crate::project::project_graph`]); a
    /// project-level query, not keyed on a single file.
    ProjectGraph,
    /// The plain, value-comparable project membership derived from
    /// [`ProjectFiles`] ([`crate::project::workspace_project`]).
    WorkspaceProject,
    /// The cross-file package-load graph ([`crate::project::package_graph`]); a
    /// project-level query, not keyed on a single file.
    PackageGraph,
    /// A file's merged signature scope -- its own definitions plus those of its
    /// transitively loaded local packages ([`scope_signatures`]).
    ScopeSignatures,
    /// The cross-file label resolution ([`crate::project::resolved_labels`]); a
    /// project-level query, not keyed on a single file.
    ResolvedLabels,
    /// A `.bib` file's parse tree ([`parsed_bib_document`]).
    ParsedBibDocument,
    /// A `.bib` file's per-file entry / cite-key / `@string` model
    /// ([`bib_semantic_model`]).
    BibSemanticModel,
    /// A `.bib` file's sorted, distinct cite-key set ([`file_cite_names`]) -- the
    /// firewall the cross-file citation resolver consumes.
    FileCiteNames,
    /// A `.tex` file's bibliography-resource targets + `\nocite{*}` flag
    /// ([`file_cite_facts`]) -- the per-file citation firewall.
    FileCiteFacts,
    /// The cross-file citation resolution ([`crate::project::resolved_citations`]);
    /// a project-level query, not keyed on a single file.
    ResolvedCitations,
    /// A `.sty` file's statically-declared option surface
    /// ([`file_package_option_facts`]) -- the firewall the cross-file
    /// package-option resolver consumes.
    FilePackageOptionFacts,
    /// The cross-file package-option model
    /// ([`crate::project::options::resolved_package_options`]); a project-level
    /// query, not keyed on a single file.
    ResolvedPackageOptions,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryLogEntry {
    pub kind: QueryKind,
    /// Project-level queries have no file subject.
    pub file: Option<SourceFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseDiagnosticData {
    pub message: String,
    pub start: usize,
    pub end: usize,
}

/// Cache the green tree and diagnostics together. Salsa tracks the inputs
/// but cannot compare parse outputs because GreenNode does not implement its
/// value contract.
#[derive(Debug, Clone)]
pub struct ParsedDocument {
    pub green: rowan::GreenNode,
    pub diagnostics: Vec<ParseDiagnosticData>,
}

/// The BibTeX counterpart of [`ParsedDocument`]. Salsa tracks input changes
/// because it cannot compare green trees.
#[derive(Debug, Clone)]
pub struct ParsedBibDocument {
    pub green: rowan::GreenNode,
    pub diagnostics: Vec<ParseDiagnosticData>,
}

/// The cached parse and the inputs that produced it. A fragment must use
/// the base's scanned context so it lexes the same way as the full file.
/// The base shares the buffer's text allocation.
#[derive(Debug, Clone)]
pub struct PrevParse {
    pub text: Arc<str>,
    pub green: rowan::GreenNode,
    pub errors: Vec<SyntaxError>,
    pub ctx: ParseCtx,
    pub config: LexConfig,
    /// Keep only the declarations that can affect the tree, so changing a
    /// command alias does not invalidate this base.
    pub declared: ResolvedDeclarations,
}

impl PrevParse {
    /// Reuse the cached tree only when both the text and parse inputs match.
    fn is_current(
        &self,
        text: &Arc<str>,
        config: LexConfig,
        declared: &ResolvedDeclarations,
    ) -> bool {
        self.config == config
            && &self.declared == declared
            // Editor reads usually share the allocation. A disk reread can have
            // the same contents at a different address.
            && (Arc::ptr_eq(&self.text, text) || *self.text == **text)
    }

    fn as_reparse_base<'a>(&'a self, declared: &'a ResolvedDeclarations) -> ReparseBase<'a> {
        ReparseBase::from_parts(
            &self.text,
            &self.green,
            &self.errors,
            &self.ctx,
            self.config,
            declared,
        )
    }
}

/// How many files may hold a reparse base at once.
const MAX_REPARSE_BASES: usize = 64;
/// How many edits may queue for one file before the chain is abandoned.
const MAX_CHAIN_EDITS: usize = 16;
/// How many inserted bytes may queue for one file before the chain is abandoned.
const MAX_CHAIN_INSERT_BYTES: usize = 64 * 1024;

#[salsa::db]
pub trait IncrementalDb: salsa::Database {
    fn record_query(&self, entry: QueryLogEntry);

    /// Reparse state is mutable and separate from Salsa's dependency graph.
    /// The query produces the same parse regardless of whether a cache entry is
    /// present. The default implementation leaves uncached database hosts on the
    /// full parse path.
    fn reparse_prev(&self, _file: SourceFile) -> Option<Arc<PrevParse>> {
        None
    }

    /// Append a known transform. Clear the chain on `None` because a reload or
    /// whole-buffer replacement leaves the prior edits anchored to the wrong text.
    fn reparse_stage_edits(&self, _file: SourceFile, _edits: Option<Vec<Edit>>) {}

    /// Peek at `file`'s pending chain without draining it.
    ///
    /// Peek rather than take, because the query that reads this may be cancelled
    /// before it stores a result; draining here would lose the chain for the retry.
    /// [`reparse_store`](Self::reparse_store) drains the prefix that was consumed.
    fn reparse_pending_edits(&self, _file: SourceFile) -> Vec<Edit> {
        Vec::new()
    }

    /// Install `prev` as `file`'s base and drop the first `consumed` pending edits.
    ///
    /// `tier` says whether a splice actually landed, which is what promotes the
    /// entry to the cache's *hot* class.
    fn reparse_store(
        &self,
        _file: SourceFile,
        _prev: PrevParse,
        _tier: Option<ReparseTier>,
        _consumed: usize,
    ) {
    }

    fn reparse_evict(&self, _file: SourceFile) {}
}

/// Cross-file position queries share an index for this exact source revision.
/// The buffer owns both the shared text and its table, so a live editor buffer
/// cannot supply a newer table to an older analysis snapshot.
#[salsa::tracked(returns(ref), no_eq)]
pub fn file_buffer(
    db: &dyn IncrementalDb,
    file: SourceFile,
    encoding: PositionEncoding,
) -> TextBuffer {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FileBuffer,
        file: Some(file),
    });
    TextBuffer::new(Arc::clone(file.text(db)), encoding)
}

#[salsa::tracked(returns(ref), no_eq, unsafe(non_salsa_values))]
pub fn parsed_document(db: &dyn IncrementalDb, file: SourceFile) -> ParsedDocument {
    db.record_query(QueryLogEntry {
        kind: QueryKind::ParsedDocument,
        file: Some(file),
    });

    // Parse with the config implied by the file's extension: a `.sty`/`.cls` is
    // loaded under an implicit `\makeatletter` (`LatexFlavor::Package`), so `@` is
    // a letter throughout, and a `.dtx` runs the docstrip mode.
    // `file_kind_or_tex` reads only the path name.
    let config = file_kind_or_tex(file.path(db)).lex_config();
    // Depend only on parse-facing declarations. A command alias cannot affect
    // pairing or lexer modes.
    let declared = parse_declarations(db, file)
        .as_deref()
        .unwrap_or_else(|| empty_declarations());
    let text = file.text(db);

    let staged = db.reparse_pending_edits(file);
    let prev = db.reparse_prev(file);

    // The chain's net effect is zero. Keep it anchored to this base so later
    // edits still replay from the same text.
    if let Some(prev) = prev
        .as_ref()
        .filter(|prev| prev.is_current(text, config, declared))
    {
        return ParsedDocument {
            green: prev.green.clone(),
            diagnostics: to_diagnostics(&prev.errors),
        };
    }

    // Replay the editor's edit chain. A whole-text diff would scan the input
    // before the reparser can tell whether a local splice is worthwhile.
    let reparsed = prev
        .as_ref()
        .and_then(|prev| reparse_edits(&prev.as_reparse_base(declared), &staged, text));

    let tier = reparsed.as_ref().map(|r| r.tier);
    let (green, errors) = match reparsed {
        Some(r) => (r.green, r.errors),
        None => {
            let (parsed, ctx) = parse_with_declarations_resolved(text, config, declared);
            let (green, errors) = (parsed.green, parsed.errors);
            db.reparse_store(
                file,
                PrevParse {
                    text: text.clone(),
                    green: green.clone(),
                    errors: errors.clone(),
                    ctx,
                    config,
                    declared: declared.clone(),
                },
                tier,
                staged.len(),
            );
            return ParsedDocument {
                diagnostics: to_diagnostics(&errors),
                green,
            };
        }
    };

    // A successful splice proves that the scanned context still applies.
    let ctx = prev
        .as_ref()
        .map(|prev| prev.ctx.clone())
        .unwrap_or_default();
    // Publish the base only after parsing succeeds. Drain just the consumed
    // prefix so an edit staged during the parse survives.
    db.reparse_store(
        file,
        PrevParse {
            text: text.clone(),
            green: green.clone(),
            errors: errors.clone(),
            ctx,
            config,
            declared: declared.clone(),
        },
        tier,
        staged.len(),
    );

    ParsedDocument {
        green,
        diagnostics: to_diagnostics(&errors),
    }
}

fn to_diagnostics(errors: &[SyntaxError]) -> Vec<ParseDiagnosticData> {
    errors
        .iter()
        .map(|error| ParseDiagnosticData {
            message: error.message.clone(),
            start: error.start,
            end: error.end,
        })
        .collect()
}

/// The parse diagnostics for `file` (empty when the file parses cleanly).
pub fn parse_diagnostics(db: &dyn IncrementalDb, file: SourceFile) -> &[ParseDiagnosticData] {
    &parsed_document(db, file).diagnostics
}

/// Materialize the cached parse for `file` as a fresh `SyntaxNode` cursor.
pub fn parsed_tree_root(db: &dyn IncrementalDb, file: SourceFile) -> SyntaxNode {
    SyntaxNode::new_root(parsed_document(db, file).green.clone())
}

/// Build the per-file semantic model from the cached parse. Salsa can retain
/// downstream memos when the model stays equal after an edit.
#[salsa::tracked(returns(ref))]
pub fn semantic_model(db: &dyn IncrementalDb, file: SourceFile) -> SemanticModel {
    db.record_query(QueryLogEntry {
        kind: QueryKind::SemanticModel,
        file: Some(file),
    });
    SemanticModel::build_with_declarations(
        &parsed_tree_root(db, file),
        semantic_declarations(db, file)
            .as_deref()
            .unwrap_or_else(|| empty_declarations()),
    )
}

/// Scan user-defined command and environment signatures. When the scanned
/// signatures stay equal, a prose edit leaves completion's memo valid.
#[salsa::tracked(returns(ref))]
pub fn document_signatures(db: &dyn IncrementalDb, file: SourceFile) -> SignatureDb {
    db.record_query(QueryLogEntry {
        kind: QueryKind::DocumentSignatures,
        file: Some(file),
    });
    scan_definitions(&parsed_tree_root(db, file))
}

/// Merge local package signatures in load order, then document definitions,
/// then explicit project declarations. This lets users override inferred
/// signatures. The equality check prevents unrelated text edits from causing
/// downstream work.
#[salsa::tracked(returns(ref))]
pub fn scope_signatures(db: &dyn IncrementalDb, file: SourceFile) -> SignatureDb {
    db.record_query(QueryLogEntry {
        kind: QueryKind::ScopeSignatures,
        file: Some(file),
    });

    let project = workspace_project(db);
    let graph = package_graph(db);
    let by_path: HashMap<&Path, SourceFile> = project
        .members
        .iter()
        .map(|member| (member.path.as_path(), member.file))
        .collect();

    let mut merged = SignatureDb::default();
    for loaded in graph.transitively_loaded(file.path(db)) {
        if let Some(&member) = by_path.get(loaded.as_path()) {
            // Tag each merged name with the package's file stem, so hover can
            // name the defining package (mirrors `semantic::load`).
            match loaded.file_stem().and_then(|s| s.to_str()) {
                Some(origin) => {
                    merged.merge_from(document_signatures(db, member), Some(origin));
                }
                None => merged.merge_from(document_signatures(db, member), None),
            }
        }
    }
    merged.merge_from(document_signatures(db, file), None);
    // Use the same precedence as the disk-backed signature collector.
    // Command aliases do not change argument signatures.
    if let Some(declared) = parse_declarations(db, file).as_deref() {
        merged.merge_declarations(declared);
    }
    merged
}

/// Completion-only names, separate from formatter and linter signatures.
#[salsa::tracked(returns(ref))]
pub fn document_expl3_symbols(db: &dyn IncrementalDb, file: SourceFile) -> Vec<Expl3Symbol> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::DocumentExpl3Symbols,
        file: Some(file),
    });
    expl3_symbols::collect(&parsed_tree_root(db, file))
}

#[salsa::tracked(returns(ref))]
pub fn document_expl3_modes(db: &dyn IncrementalDb, file: SourceFile) -> Expl3ModeIndex {
    db.record_query(QueryLogEntry {
        kind: QueryKind::DocumentExpl3Modes,
        file: Some(file),
    });
    Expl3ModeIndex::build(
        &parsed_tree_root(db, file),
        file_kind_or_tex(file.path(db)).lex_config().dtx,
    )
}

/// Reuse the signature scope's package membership without assigning signatures.
#[salsa::tracked(returns(ref))]
pub fn scope_expl3_symbols(db: &dyn IncrementalDb, file: SourceFile) -> Vec<Expl3Symbol> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::ScopeExpl3Symbols,
        file: Some(file),
    });
    let project = workspace_project(db);
    let graph = package_graph(db);
    let by_path: HashMap<&Path, SourceFile> = project
        .members
        .iter()
        .map(|member| (member.path.as_path(), member.file))
        .collect();
    let mut names = std::collections::BTreeMap::new();
    for loaded in graph.transitively_loaded(file.path(db)) {
        if let Some(&member) = by_path.get(loaded.as_path()) {
            for symbol in document_expl3_symbols(db, member) {
                names.insert(symbol.name.clone(), symbol.kind);
            }
        }
    }
    for symbol in document_expl3_symbols(db, file) {
        names.insert(symbol.name.clone(), symbol.kind);
    }
    names
        .into_iter()
        .map(|(name, kind)| Expl3Symbol { name, kind })
        .collect()
}

/// Pair ltxdoc documentation with the code it describes. Salsa preserves
/// dependent results when the associations stay equal.
#[salsa::tracked(returns(ref))]
pub fn doc_associations(db: &dyn IncrementalDb, file: SourceFile) -> Vec<DocAssociation> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::DocAssociations,
        file: Some(file),
    });
    build_doc_associations(&parsed_tree_root(db, file))
}

/// Keep include targets without ranges so edits that only shift offsets
/// do not invalidate the project graph. Resolve relative names from the
/// source file's directory.
#[salsa::tracked(returns(ref))]
pub fn include_edges(db: &dyn IncrementalDb, file: SourceFile) -> Vec<IncludeEdgeKey> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::IncludeEdges,
        file: Some(file),
    });
    let root = parsed_tree_root(db, file);
    collect_include_edge_keys(&root, file.path(db).parent())
}

/// Keep local package targets without ranges. Edits that leave the loads
/// unchanged do not invalidate the package graph.
#[salsa::tracked(returns(ref))]
pub fn package_edges(db: &dyn IncrementalDb, file: SourceFile) -> Vec<PackageEdgeKey> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::PackageEdges,
        file: Some(file),
    });
    let root = parsed_tree_root(db, file);
    collect_package_edge_keys(&root, file.path(db).parent())
}

/// Keep only distinct label names, sorted for stable equality. Prose edits
/// and edits that only move definitions leave cross-file resolution valid.
#[salsa::tracked(returns(ref))]
pub fn file_labels(db: &dyn IncrementalDb, file: SourceFile) -> Vec<SmolStr> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FileLabels,
        file: Some(file),
    });
    document_label_names(semantic_model(db, file))
}

/// Track distinct reference keys without ranges so `unreferenced-label`
/// is recomputed only when the set of references changes.
#[salsa::tracked(returns(ref))]
pub fn file_refs(db: &dyn IncrementalDb, file: SourceFile) -> Vec<SmolStr> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FileRefs,
        file: Some(file),
    });
    document_ref_names(semantic_model(db, file))
}

/// Track glossary keys without ranges so prose edits leave the completion
/// namespace unchanged. Completion unions the sets over the include component.
#[salsa::tracked(returns(ref))]
pub fn file_glossary_keys(db: &dyn IncrementalDb, file: SourceFile) -> Vec<SmolStr> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FileGlossaryKeys,
        file: Some(file),
    });
    document_glossary_keys(semantic_model(db, file))
}

/// Project the root marker without retaining syntax or ranges so prose edits
/// backdate the scope input.
#[salsa::tracked(returns(ref))]
pub(crate) fn file_document_root(
    db: &dyn IncrementalDb,
    file: SourceFile,
) -> crate::project::scopes::DocumentRoot {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FileIsDocumentRoot,
        file: Some(file),
    });
    crate::project::scopes::DocumentRoot::detect(&parsed_tree_root(db, file))
}

pub fn file_is_document_root(db: &dyn IncrementalDb, file: SourceFile) -> &bool {
    match file_document_root(db, file) {
        crate::project::scopes::DocumentRoot::None => &false,
        _ => &true,
    }
}

/// Keep the option declarations and processing flags used in cross-file
/// resolution. A body edit that changes neither leaves that resolution valid.
#[salsa::tracked(returns(ref))]
pub fn file_package_option_facts(
    db: &dyn IncrementalDb,
    file: SourceFile,
) -> Option<PackageOptionFacts> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FilePackageOptionFacts,
        file: Some(file),
    });
    package_option_facts(
        file.path(db),
        &parsed_tree_root(db, file),
        semantic_model(db, file),
    )
}

/// Salsa tracks changes to the text because green trees cannot be
/// compared. The caller chooses this query for BibTeX, including buffers
/// whose synthetic paths have no extension.
#[salsa::tracked(returns(ref), no_eq, unsafe(non_salsa_values))]
pub fn parsed_bib_document(db: &dyn IncrementalDb, file: SourceFile) -> ParsedBibDocument {
    db.record_query(QueryLogEntry {
        kind: QueryKind::ParsedBibDocument,
        file: Some(file),
    });

    let parsed = crate::bib::parse(file.text(db));
    let diagnostics = parsed
        .errors
        .into_iter()
        .map(|error| ParseDiagnosticData {
            message: error.message,
            start: error.start,
            end: error.end,
        })
        .collect();

    ParsedBibDocument {
        green: parsed.green,
        diagnostics,
    }
}

/// The `.bib` parse diagnostics for `file` (empty when it parses cleanly).
pub fn bib_parse_diagnostics(db: &dyn IncrementalDb, file: SourceFile) -> &[ParseDiagnosticData] {
    &parsed_bib_document(db, file).diagnostics
}

/// Materialize the cached `.bib` parse for `file` as a fresh bib `SyntaxNode`.
pub fn parsed_bib_tree_root(db: &dyn IncrementalDb, file: SourceFile) -> BibSyntaxNode {
    BibSyntaxNode::new_root(parsed_bib_document(db, file).green.clone())
}

/// Build the BibTeX semantic model. Salsa retains dependent results when
/// the model stays equal after an edit.
#[salsa::tracked(returns(ref))]
pub fn bib_semantic_model(db: &dyn IncrementalDb, file: SourceFile) -> BibModel {
    db.record_query(QueryLogEntry {
        kind: QueryKind::BibSemanticModel,
        file: Some(file),
    });
    BibModel::build(&parsed_bib_tree_root(db, file))
}

/// Keep distinct cite keys without ranges so edits to entry fields or
/// positions preserve the cross-file citation memo.
#[salsa::tracked(returns(ref))]
pub fn file_cite_names(db: &dyn IncrementalDb, file: SourceFile) -> Vec<SmolStr> {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FileCiteNames,
        file: Some(file),
    });
    document_cite_names(bib_semantic_model(db, file))
}

/// Keep the bibliography paths, root flag, and wildcard used in cross-file
/// citation resolution. When they stay equal, edits to prose and cite keys
/// leave the project memo valid.
#[derive(Debug, Clone, PartialEq, Eq, salsa::SalsaValue)]
pub struct FileCiteFacts {
    pub bib_targets: Vec<BibTarget>,
    pub nocite_all: bool,
}

#[salsa::tracked(returns(ref))]
pub fn file_cite_facts(db: &dyn IncrementalDb, file: SourceFile) -> FileCiteFacts {
    db.record_query(QueryLogEntry {
        kind: QueryKind::FileCiteFacts,
        file: Some(file),
    });
    let root = parsed_tree_root(db, file);
    FileCiteFacts {
        bib_targets: collect_bib_resource_targets(&root, file.path(db).parent()),
        nocite_all: semantic_model(db, file).has_wildcard_nocite(),
    }
}

#[derive(Default)]
struct FileReparseState {
    prev: Option<Arc<PrevParse>>,
    pending: Vec<Edit>,
    /// Logical timestamp of the last store, for LRU ordering.
    used: u64,
    /// A staged editor edit or successful splice marks the entry hot.
    hot: bool,
}

/// Keep the base and pending edits under one lock so storing a new base
/// and draining its consumed edits cannot race a stage.
#[derive(Default)]
struct ReparseCache {
    files: HashMap<SourceFile, FileReparseState>,
    clock: u64,
}

impl ReparseCache {
    fn touch(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// Evict cold entries first. Project-wide queries can parse many files
    /// once, and those parses should not displace bases for active buffers.
    fn evict_if_full(&mut self) {
        if self.files.len() <= MAX_REPARSE_BASES {
            return;
        }
        let mut stamps: Vec<(bool, u64, SourceFile)> = self
            .files
            .iter()
            .map(|(&file, state)| (state.hot, state.used, file))
            .collect();
        // Sort by reuse class and timestamp because a file handle has no ordering.
        stamps.sort_unstable_by_key(|&(hot, used, _)| (hot, used));
        let excess = self.files.len() - MAX_REPARSE_BASES;
        for (_, _, file) in stamps.into_iter().take(excess) {
            self.files.remove(&file);
        }
    }
}

#[salsa::db]
pub struct IncrementalDatabase {
    storage: salsa::Storage<Self>,
    /// Query execution is recorded only while a test or benchmark is observing
    /// it. Production sessions never clear the log, so eagerly recording every
    /// execution would retain one entry per invalidated query indefinitely.
    query_log_enabled: Arc<AtomicBool>,
    query_log: Arc<Mutex<Vec<QueryLogEntry>>>,
    /// Map paths to stable inputs so successive edits reuse the same query
    /// memos and project membership.
    files: Arc<Mutex<HashMap<PathBuf, SourceFile>>>,
    /// Share reparse bases and pending edits with cloned database handles.
    /// [`IncrementalDb::reparse_prev`] explains why the cache is outside Salsa.
    reparse_cache: Arc<Mutex<ReparseCache>>,
}

impl Default for IncrementalDatabase {
    fn default() -> Self {
        let db = Self {
            storage: salsa::Storage::new(None),
            query_log_enabled: Arc::new(AtomicBool::new(false)),
            query_log: Arc::new(Mutex::new(Vec::new())),
            files: Arc::new(Mutex::new(HashMap::new())),
            reparse_cache: Arc::new(Mutex::new(ReparseCache::default())),
        };
        // Project queries read their membership unconditionally; the
        // explicit empty value is the workspace before its first path arrives.
        let _ = ProjectFiles::builder(Vec::new())
            .files_durability(salsa::Durability::MEDIUM)
            .new(&db);
        let _ = BibliographyAliasesInput::builder(Vec::new())
            .aliases_durability(salsa::Durability::MEDIUM)
            .new(&db);
        db
    }
}

/// Clones share the Salsa storage and path map. Keep them short-lived:
/// a write cancels outstanding reads and waits for their snapshots to drop.
impl Clone for IncrementalDatabase {
    fn clone(&self) -> Self {
        Self {
            storage: self.storage.clone(),
            query_log_enabled: Arc::clone(&self.query_log_enabled),
            query_log: Arc::clone(&self.query_log),
            files: Arc::clone(&self.files),
            reparse_cache: Arc::clone(&self.reparse_cache),
        }
    }
}

impl std::fmt::Debug for IncrementalDatabase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncrementalDatabase")
            .finish_non_exhaustive()
    }
}

/// Recover locks after a read job panics so that poisoning cannot stop the
/// writer. The maps and vectors are changed in single operations and have
/// no partially updated relationship to repair.
fn recover_poison<T>(err: std::sync::PoisonError<T>) -> T {
    err.into_inner()
}

/// Normalize path keys lexically so unsaved files deduplicate without
/// filesystem access or symlink resolution.
pub fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Monotonic counter minting unique synthetic paths for in-memory documents, so
/// two of them never alias in a path-keyed query. Unique-within-process is
/// sufficient; this sidesteps a `uuid` dependency.
static MEM_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

impl IncrementalDatabase {
    /// Track an in-memory document with no on-disk path. Each call mints a
    /// unique synthetic path. Used by tests and one-shot single-file checks; the
    /// LSP/CLI use [`upsert_file`](Self::upsert_file) with the real path.
    pub fn add_file(&self, text: impl Into<Arc<str>>) -> SourceFile {
        let n = MEM_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = PathBuf::from(format!("<mem>/{n}.tex"));
        SourceFile::builder(path, text.into(), None)
            .path_durability(salsa::Durability::HIGH)
            .declarations_durability(salsa::Durability::HIGH)
            .new(self)
    }

    pub fn set_file_text(&mut self, file: SourceFile, text: impl Into<Arc<str>>) {
        file.set_text(self).to(text.into());
    }

    /// Publish this file's declarations, leaving its memos warm on equal values.
    pub fn set_file_declarations(
        &mut self,
        file: SourceFile,
        declared: impl Into<Arc<ResolvedDeclarations>>,
    ) -> bool {
        let declared = declared.into();
        let current = declarations(self, file);
        if std::ptr::eq(current, declared.as_ref()) || *current == *declared {
            return false;
        }
        file.set_declarations(self)
            .to((!declared.is_empty()).then_some(declared));
        true
    }

    /// Publish one bibliography search-path resolution. Paths are normalized to
    /// the same lexical absolute form as [`upsert_file`](Self::upsert_file), and
    /// the sorted vector keeps the salsa input deterministic.
    pub fn set_bibliography_alias(&mut self, requested: &Path, actual: &Path) -> bool {
        let requested = normalize_path(requested);
        let actual = normalize_path(actual);
        let input = BibliographyAliasesInput::get(self);
        let mut aliases = input.aliases(self).clone();
        match aliases.binary_search_by(|(path, _)| path.cmp(&requested)) {
            Ok(index) if aliases[index].1 == actual => return false,
            Ok(index) => aliases[index].1 = actual,
            Err(index) => aliases.insert(index, (requested, actual)),
        }
        input
            .set_aliases(self)
            .with_durability(salsa::Durability::MEDIUM)
            .to(aliases);
        true
    }

    pub fn bibliography_alias(&self, requested: &Path) -> Option<&Path> {
        let requested = normalize_path(requested);
        let aliases = BibliographyAliasesInput::get(self).aliases(self);
        aliases
            .binary_search_by(|(path, _)| path.cmp(&requested))
            .ok()
            .map(|index| aliases[index].1.as_path())
    }

    /// Insert or update the input for `path`, reusing the existing `SourceFile`
    /// when one is already tracked. The hot path for editor buffers: a keystroke
    /// updates the text of an existing input so unchanged downstream queries stay
    /// cached.
    pub fn upsert_file(&mut self, path: &Path, text: impl Into<Arc<str>>) -> SourceFile {
        self.upsert_file_inner(path, text.into(), None)
    }

    /// Insert or update a source using declarations resolved by the filesystem layer.
    pub fn upsert_file_with_declarations(
        &mut self,
        path: &Path,
        text: impl Into<Arc<str>>,
        declared: Arc<ResolvedDeclarations>,
    ) -> SourceFile {
        self.upsert_file_inner(path, text.into(), Some(declared))
    }

    fn upsert_file_inner(
        &mut self,
        path: &Path,
        text: Arc<str>,
        declared: Option<Arc<ResolvedDeclarations>>,
    ) -> SourceFile {
        let key = normalize_path(path);
        let existing = self
            .files
            .lock()
            .unwrap_or_else(recover_poison)
            .get(&key)
            .copied();
        match existing {
            Some(file) => {
                // Salsa setters bump the revision even for equal text. Try the shared
                // pointer first, then compare bytes for separately loaded copies.
                let unchanged = {
                    let tracked = file.text(self);
                    Arc::ptr_eq(tracked, &text) || **tracked == *text
                };
                if !unchanged {
                    file.set_text(self).to(text);
                }
                if let Some(declared) = declared {
                    self.set_file_declarations(file, declared);
                }
                file
            }
            None => {
                // Store the normalized key as the input's path so `\input`/bib
                // resolution (which joins onto `file.path(db).parent()`) lands in
                // the same normalized space as the member set.
                let file =
                    SourceFile::builder(key.clone(), text, declared.filter(|d| !d.is_empty()))
                        .path_durability(salsa::Durability::HIGH)
                        .declarations_durability(salsa::Durability::HIGH)
                        .new(self);
                self.files
                    .lock()
                    .unwrap_or_else(recover_poison)
                    .insert(key, file);
                self.sync_project_files();
                file
            }
        }
    }

    /// Every currently-tracked `(normalized path, input)` pair, sorted by path.
    pub fn tracked_files(&self) -> Vec<(PathBuf, SourceFile)> {
        let mut files: Vec<(PathBuf, SourceFile)> = self
            .files
            .lock()
            .unwrap_or_else(recover_poison)
            .iter()
            .map(|(path, &file)| (path.clone(), file))
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files
    }

    /// Publish the path map's membership as one value-comparable salsa input.
    /// Text edits never call this method; adding or removing a path replaces the
    /// singleton value, which leaves downstream project queries with one memo
    /// generation instead of minting an immortal interned project id.
    fn sync_project_files(&mut self) {
        let files: Vec<SourceFile> = self
            .tracked_files()
            .into_iter()
            .map(|(_, file)| file)
            .collect();
        let input = ProjectFiles::get(self);
        if input.files(self) == &files {
            return;
        }
        input
            .set_files(self)
            .with_durability(salsa::Durability::MEDIUM)
            .to(files);
    }

    /// The `SourceFile` input currently tracked for `path`, if any. Read-only:
    /// unlike [`upsert_file`](Self::upsert_file) it never inserts, so it is safe
    /// to call on a shared clone (the language server's read path uses it to find
    /// the cached parse for the buffer under the cursor).
    pub fn lookup_file(&self, path: &Path) -> Option<SourceFile> {
        let files = self.files.lock().unwrap_or_else(recover_poison);
        // Project resolution and file_path already return normalized keys.
        // Only aliases need another allocation and component walk.
        if path.is_absolute()
            && let Some(file) = files.get(path)
        {
            return Some(*file);
        }
        files.get(&normalize_path(path)).copied()
    }

    /// Stop tracking a path and return its input. Removing it from the path
    /// map ensures reopening the path creates a fresh input. Salsa retains the
    /// old input in its storage.
    pub fn remove_file(&mut self, path: &Path) -> Option<SourceFile> {
        let removed = self
            .files
            .lock()
            .unwrap_or_else(recover_poison)
            .remove(&normalize_path(path));
        // The old base can never be reused because reopening creates a fresh input.
        if let Some(file) = removed {
            self.sync_project_files();
            self.reparse_evict(file);
            // Salsa retains the input handle after removal. Release the project
            // declarations it owned so closed projects do not keep them alive.
            if file.declarations(self).is_some() {
                file.set_declarations(self).to(None);
                // Release the declaration values held by the two projections.
                let _ = parse_declarations(self, file);
                let _ = semantic_declarations(self, file);
            }
        }
        removed
    }

    /// Count reparse cache entries for tests. Parse results are identical
    /// whether the cache was used or not.
    pub fn reparse_cache_len(&self) -> usize {
        self.reparse_cache
            .lock()
            .unwrap_or_else(recover_poison)
            .files
            .len()
    }

    pub fn file_text(&self, file: SourceFile) -> &str {
        file.text(self)
    }

    /// Check whether a read job can reuse the cached parse for its captured
    /// text. Shared allocations match by pointer, disk rereads by content.
    pub fn text_is_current(&self, file: SourceFile, text: &str) -> bool {
        let tracked: &str = file.text(self);
        let same_bytes = std::ptr::eq(tracked.as_ptr(), text.as_ptr());
        (same_bytes && tracked.len() == text.len()) || tracked == text
    }

    pub fn file_path(&self, file: SourceFile) -> &Path {
        file.path(self)
    }

    /// Parse diagnostics for `file` (empty when it parses cleanly).
    pub fn parse_diagnostics(&self, file: SourceFile) -> &[ParseDiagnosticData] {
        parse_diagnostics(self, file)
    }

    /// A fresh `SyntaxNode` over the cached parse tree.
    pub fn parsed_tree(&self, file: SourceFile) -> SyntaxNode {
        parsed_tree_root(self, file)
    }

    /// The file's range-free inclusion edges.
    pub fn include_edges(&self, file: SourceFile) -> &[IncludeEdgeKey] {
        include_edges(self, file)
    }

    /// The file's per-file label/reference model.
    pub fn semantic_model(&self, file: SourceFile) -> &SemanticModel {
        semantic_model(self, file)
    }

    /// The file's scanned user-definition signatures.
    pub fn document_signatures(&self, file: SourceFile) -> &SignatureDb {
        document_signatures(self, file)
    }

    /// Associations between documentation and code in the `.dtx` file.
    pub fn doc_associations(&self, file: SourceFile) -> &[DocAssociation] {
        doc_associations(self, file)
    }

    /// The file's distinct, sorted `\label` names (the firewall feeding the
    /// cross-file resolver).
    pub fn file_labels(&self, file: SourceFile) -> &[SmolStr] {
        file_labels(self, file)
    }

    /// The file's distinct, sorted `\ref`-family key names (the reference firewall
    /// feeding the cross-file resolver for `unreferenced-label`).
    pub fn file_refs(&self, file: SourceFile) -> &[SmolStr] {
        file_refs(self, file)
    }

    /// The file's distinct, sorted glossary/acronym keys (the firewall feeding
    /// glossary key completion).
    pub fn file_glossary_keys(&self, file: SourceFile) -> &[SmolStr] {
        file_glossary_keys(self, file)
    }

    /// Whether `file` carries a `\documentclass` / `\begin{document}`.
    pub fn file_is_document_root(&self, file: SourceFile) -> bool {
        *file_is_document_root(self, file)
    }

    /// `.bib` parse diagnostics for `file` (empty when it parses cleanly).
    pub fn bib_parse_diagnostics(&self, file: SourceFile) -> &[ParseDiagnosticData] {
        bib_parse_diagnostics(self, file)
    }

    /// A fresh bib `SyntaxNode` over the cached `.bib` parse tree.
    pub fn parsed_bib_tree(&self, file: SourceFile) -> BibSyntaxNode {
        parsed_bib_tree_root(self, file)
    }

    /// The file's per-file bib model (entries, `@string` defs/uses).
    pub fn bib_semantic_model(&self, file: SourceFile) -> &BibModel {
        bib_semantic_model(self, file)
    }

    pub fn clear_query_log(&self) {
        self.query_log_enabled.store(true, Ordering::Relaxed);
        self.query_log.lock().unwrap_or_else(recover_poison).clear();
    }

    pub fn query_log(&self) -> Vec<QueryLogEntry> {
        self.query_log.lock().unwrap_or_else(recover_poison).clone()
    }

    /// Take a read-only snapshot. An outstanding snapshot delays writes.
    pub fn snapshot(&self) -> Analysis {
        Analysis(self.clone(), None)
    }

    /// Capture the request's declaration block before its buffer can close.
    pub(crate) fn snapshot_for(&self, path: &Path) -> Analysis {
        let declared = self
            .lookup_file(path)
            .and_then(|file| file.declarations(self).clone());
        Analysis(self.clone(), declared)
    }
}

/// Read-only database handle. Restrict writes to the worker that owns the
/// [`IncrementalDatabase`], and drop snapshots promptly so writes can proceed.
pub struct Analysis(IncrementalDatabase, Option<Arc<ResolvedDeclarations>>);

impl Analysis {
    /// Allow diagnostics supersession to cancel this reader without affecting other snapshots.
    pub(crate) fn cancellation_token(&self) -> salsa::CancellationToken {
        salsa::Database::cancellation_token(&self.0)
    }

    /// The snapshot's text and reusable position index for a cross-file result.
    pub fn file_buffer(&self, file: SourceFile, encoding: PositionEncoding) -> &TextBuffer {
        file_buffer(&self.0, file, encoding)
    }

    pub fn lookup_file(&self, path: &Path) -> Option<SourceFile> {
        self.0.lookup_file(path)
    }

    pub fn file_text(&self, file: SourceFile) -> &str {
        self.0.file_text(file)
    }

    /// Check whether this snapshot has the text the read job captured.
    pub fn text_is_current(&self, file: SourceFile, text: &str) -> bool {
        self.0.text_is_current(file, text)
    }

    /// The normalized path `file` is tracked under (its cross-file identity).
    pub fn file_path(&self, file: SourceFile) -> &Path {
        self.0.file_path(file)
    }

    /// Every currently-tracked `(normalized path, input)` pair, sorted by path.
    pub fn tracked_files(&self) -> Vec<(PathBuf, SourceFile)> {
        self.0.tracked_files()
    }

    pub fn declarations(&self, file: SourceFile) -> &ResolvedDeclarations {
        declarations(&self.0, file)
    }

    /// Use the request's captured declarations when reparsing its live buffer.
    pub(crate) fn buffer_declarations(&self, path: &Path) -> &ResolvedDeclarations {
        self.1
            .as_deref()
            .or_else(|| self.lookup_file(path).map(|file| self.declarations(file)))
            .unwrap_or_else(|| empty_declarations())
    }

    /// Parse diagnostics for `file` (empty when it parses cleanly).
    pub fn parse_diagnostics(&self, file: SourceFile) -> &[ParseDiagnosticData] {
        self.0.parse_diagnostics(file)
    }

    /// A fresh `SyntaxNode` over the cached parse tree.
    pub fn parsed_tree(&self, file: SourceFile) -> SyntaxNode {
        self.0.parsed_tree(file)
    }

    /// The file's per-file label/reference model (for lint rules).
    pub fn semantic_model(&self, file: SourceFile) -> &SemanticModel {
        self.0.semantic_model(file)
    }

    /// Whether `file` carries a `\documentclass` / `\begin{document}` -- label
    /// hover's anchor for the aux root (the directory the compiler ran in).
    pub fn file_is_document_root(&self, file: SourceFile) -> bool {
        self.0.file_is_document_root(file)
    }

    /// The file's scanned user-definition signatures (for completion).
    pub fn document_signatures(&self, file: SourceFile) -> &SignatureDb {
        self.0.document_signatures(file)
    }

    /// The file's distinct, sorted glossary/acronym keys (for completion).
    pub fn file_glossary_keys(&self, file: SourceFile) -> &[SmolStr] {
        self.0.file_glossary_keys(file)
    }

    /// `.bib` parse diagnostics for `file` (empty when it parses cleanly).
    pub fn bib_parse_diagnostics(&self, file: SourceFile) -> &[ParseDiagnosticData] {
        self.0.bib_parse_diagnostics(file)
    }

    /// A fresh bib `SyntaxNode` over the cached `.bib` parse tree.
    pub fn parsed_bib_tree(&self, file: SourceFile) -> BibSyntaxNode {
        self.0.parsed_bib_tree(file)
    }

    /// The file's per-file bib model (entries, `@string` defs/uses).
    pub fn bib_semantic_model(&self, file: SourceFile) -> &BibModel {
        self.0.bib_semantic_model(file)
    }

    /// The current canonically ordered project membership.
    pub fn project_members(&self) -> &[ProjectMember] {
        &workspace_project(&self.0).members
    }

    /// Resolve the current project's cross-file label and citation models (the
    /// inputs the cross-file lint rules consume). The returned references borrow
    /// the snapshot's salsa storage, so they live as long as this `Analysis`.
    pub fn resolve_project(&self) -> (&ResolvedLabels, &ResolvedCitations) {
        (resolved_labels(&self.0), resolved_citations(&self.0))
    }

    /// Compute `file`'s merged signature scope ([`scope_signatures`]): its own
    /// scanned definitions plus those of every package it transitively loads
    /// from the current project. The formatter and completion consume this.
    pub fn scope_signatures(&self, file: SourceFile) -> &SignatureDb {
        scope_signatures(&self.0, file)
    }

    pub fn expl3_symbols(&self, file: SourceFile) -> &[Expl3Symbol] {
        scope_expl3_symbols(&self.0, file)
    }

    pub fn expl3_modes(&self, file: SourceFile) -> &Expl3ModeIndex {
        document_expl3_modes(&self.0, file)
    }

    /// Resolve the current project's package-load graph ([`package_graph`]).
    pub fn include_graph(&self) -> &crate::project::IncludeGraph {
        crate::project::project_graph(&self.0)
    }

    pub fn package_graph(&self) -> &crate::project::PackageGraph {
        package_graph(&self.0)
    }

    /// Resolve the current project's package-option model.
    pub fn resolve_package_options(&self) -> &ResolvedPackageOptions {
        resolved_package_options(&self.0)
    }
}

#[salsa::db]
impl salsa::Database for IncrementalDatabase {}

#[salsa::db]
impl IncrementalDb for IncrementalDatabase {
    fn record_query(&self, entry: QueryLogEntry) {
        if !self.query_log_enabled.load(Ordering::Relaxed) {
            return;
        }
        self.query_log
            .lock()
            .unwrap_or_else(recover_poison)
            .push(entry);
    }

    fn reparse_prev(&self, file: SourceFile) -> Option<Arc<PrevParse>> {
        self.reparse_cache
            .lock()
            .unwrap_or_else(recover_poison)
            .files
            .get(&file)
            .and_then(|state| state.prev.clone())
    }

    fn reparse_stage_edits(&self, file: SourceFile, edits: Option<Vec<Edit>>) {
        let mut cache = self.reparse_cache.lock().unwrap_or_else(recover_poison);

        let Some(edits) = edits else {
            // An unknown transform clears the chain. Seeding or rereading a file
            // should neither allocate an empty entry nor count as an editor edit.
            if let Some(state) = cache.files.get_mut(&file) {
                state.pending.clear();
            }
            return;
        };

        let state = cache.files.entry(file).or_default();
        state.hot = true;
        state.pending.extend(edits);

        // Enforce the budget while staging because pull diagnostics can leave
        // edits queued for many keystrokes without requesting a parse.
        let inserted: usize = state.pending.iter().map(|e| e.insert.len()).sum();
        if state.pending.len() > MAX_CHAIN_EDITS || inserted > MAX_CHAIN_INSERT_BYTES {
            state.pending.clear();
        }
    }

    fn reparse_pending_edits(&self, file: SourceFile) -> Vec<Edit> {
        self.reparse_cache
            .lock()
            .unwrap_or_else(recover_poison)
            .files
            .get(&file)
            .map(|state| state.pending.clone())
            .unwrap_or_default()
    }

    fn reparse_store(
        &self,
        file: SourceFile,
        prev: PrevParse,
        tier: Option<ReparseTier>,
        consumed: usize,
    ) {
        let mut cache = self.reparse_cache.lock().unwrap_or_else(recover_poison);
        let used = cache.touch();
        let state = cache.files.entry(file).or_default();

        state.prev = Some(Arc::new(prev));
        state.used = used;
        state.hot |= tier.is_some();
        // Drain consumed edits even if the splice failed. The newly stored base
        // already includes them, so they cannot replay against it.
        let consumed = consumed.min(state.pending.len());
        state.pending.drain(..consumed);

        cache.evict_if_full();
    }

    fn reparse_evict(&self, file: SourceFile) {
        self.reparse_cache
            .lock()
            .unwrap_or_else(recover_poison)
            .files
            .remove(&file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a base for `text` the way [`parsed_document`]'s full-parse branch does.
    fn base_for(text: &str) -> PrevParse {
        let text: Arc<str> = Arc::from(text);
        let declared = ResolvedDeclarations::default();
        let config = LexConfig::default();
        let (parse, ctx) = parse_with_declarations_resolved(&text, config, &declared);
        PrevParse {
            text,
            green: parse.green,
            errors: parse.errors,
            ctx,
            config,
            declared,
        }
    }

    /// The fast path's predicate. It has to be all three inputs, not just the text:
    /// the same bytes parse differently under a different `badness.toml` or a
    /// different file flavor, so a text-only check would hand back a stale tree the
    /// oracle never sees (this path does not splice, so nothing verifies it).
    #[test]
    fn a_base_is_current_only_for_the_inputs_it_was_parsed_under() {
        let base = base_for("\\section{Hi}\n");
        let declared = ResolvedDeclarations::default();
        let same: Arc<str> = Arc::from("\\section{Hi}\n");
        let other: Arc<str> = Arc::from("\\section{Ho}\n");

        // Equal but distinct allocations still count: a disk re-read is a fresh one.
        assert!(base.is_current(&same, LexConfig::default(), &declared));
        assert!(base.is_current(&base.text.clone(), LexConfig::default(), &declared));

        assert!(!base.is_current(&other, LexConfig::default(), &declared));
        assert!(
            !base.is_current(
                &same,
                LexConfig {
                    flavor: crate::parser::LatexFlavor::Package,
                    dtx: false,
                },
                &declared,
            ),
            "a `.sty` reads `@` as a letter, so the same bytes are a different parse"
        );

        // Only the parse-facing half is ever compared, so declaring a command
        // leaves the base usable. A base rejected here costs a full reparse on the
        // next keystroke, for an edit that cannot have changed the tree.
        let commands_only = toml::from_str::<crate::declarations::Declarations>(
            "[commands.myref]\nlike = 'cref'\n",
        )
        .expect("declarations deserialize")
        .resolve()
        .expect("declarations resolve");
        assert!(base.is_current(&same, LexConfig::default(), &commands_only.parse_tier()));
    }

    /// Eviction drops cold entries first, so a project-wide sweep cannot cost an
    /// edited buffer its base.
    #[test]
    fn eviction_prefers_cold_entries() {
        let mut db = IncrementalDatabase::default();
        let hot = db.upsert_file(Path::new("hot.tex"), "hot\n".to_owned());
        db.reparse_store(hot, base_for("hot\n"), Some(ReparseTier::Token), 0);

        for n in 0..MAX_REPARSE_BASES + 10 {
            let cold = db.upsert_file(Path::new(&format!("cold{n}.tex")), "cold\n".to_owned());
            db.reparse_store(cold, base_for("cold\n"), None, 0);
        }

        assert!(db.reparse_cache_len() <= MAX_REPARSE_BASES);
        assert!(
            db.reparse_prev(hot).is_some(),
            "the hot entry outlived every cold one"
        );
    }

    /// A store drains only the prefix its caller peeked. A stage that lands between
    /// the peek and the store describes an edit the parse never saw, and clearing
    /// wholesale would drop it.
    #[test]
    fn a_store_drains_only_the_prefix_it_consumed() {
        let mut db = IncrementalDatabase::default();
        let file = db.upsert_file(Path::new("a.tex"), "x\n".to_owned());

        db.reparse_stage_edits(
            file,
            Some(vec![Edit {
                range: 0..0,
                insert: "a".to_string(),
            }]),
        );
        let peeked = db.reparse_pending_edits(file).len();
        db.reparse_stage_edits(
            file,
            Some(vec![Edit {
                range: 0..0,
                insert: "b".to_string(),
            }]),
        );

        db.reparse_store(file, base_for("ax\n"), None, peeked);
        let left = db.reparse_pending_edits(file);
        assert_eq!(left.len(), 1, "the late stage must survive");
        assert_eq!(left[0].insert, "b");
    }

    /// A panic while holding the `files` lock poisons it, but the database must
    /// keep working afterward: `recover_poison` takes the inner guard instead of
    /// re-panicking, so a read-pool job's crash can't cascade into worker death.
    #[test]
    fn poisoned_files_lock_recovers() {
        let mut db = IncrementalDatabase::default();
        db.upsert_file(Path::new("a.tex"), "before".to_owned());

        let files = Arc::clone(&db.files);
        let poisoned = std::thread::spawn(move || {
            let _guard = files.lock().expect("first lock is unpoisoned");
            panic!("boom while holding the files lock");
        })
        .join();
        assert!(poisoned.is_err(), "the helper thread should have panicked");
        assert!(db.files.is_poisoned(), "the lock should now be poisoned");

        assert!(db.lookup_file(Path::new("a.tex")).is_some());
        db.upsert_file(Path::new("b.tex"), "after".to_owned());
        assert_eq!(db.tracked_files().len(), 2);
    }
}
