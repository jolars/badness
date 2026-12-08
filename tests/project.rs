//! Tests for the cross-file inclusion graph (`project/graph.rs`) over the salsa
//! firewall (`incremental.rs`): that the per-file `include_edges` query backdates
//! so a body edit doesn't rebuild `project_graph`, that an edge change *does*
//! rebuild it, and that unchanged workspace membership reuses the memo.
//!
//! The unit tests of the pure
//! extraction and graph algorithm live in `src/project/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use badness_dev::incremental::{
    IncrementalDatabase, IncrementalDb, QueryKind, QueryLogEntry, SourceFile,
};
use badness_dev::project::{
    CitationResolution, IncludeKind, LabelResolution, project_graph, resolved_citations,
    resolved_labels,
};

fn count_by_kind(entries: &[QueryLogEntry]) -> HashMap<QueryKind, usize> {
    let mut counts = HashMap::new();
    for entry in entries {
        *counts.entry(entry.kind).or_insert(0) += 1;
    }
    counts
}

/// The path a `SourceFile` is actually tracked under. `upsert_file` lexically
/// normalizes (absolutizes) the path, which is a no-op for the `/proj/...`
/// literals on Unix but prepends a drive prefix on Windows. Member paths and
/// assertions must use this stored form so the include-graph and resolution
/// lookups (keyed on that same normalized space) match on every platform.
fn fpath(db: &IncrementalDatabase, file: SourceFile) -> PathBuf {
    db.file_path(file).to_path_buf()
}

fn main_bib(main_text: &str, bib_text: &str) -> (IncrementalDatabase, SourceFile, SourceFile) {
    let mut db = IncrementalDatabase::default();
    let main = db.upsert_file(Path::new("/proj/main.tex"), main_text.to_string());
    let bib = db.upsert_file(Path::new("/proj/refs.bib"), bib_text.to_string());
    (db, main, bib)
}

fn main_part(main_text: &str, part_text: &str) -> (IncrementalDatabase, SourceFile, SourceFile) {
    let mut db = IncrementalDatabase::default();
    let main = db.upsert_file(Path::new("/proj/main.tex"), main_text.to_string());
    let part = db.upsert_file(Path::new("/proj/part.tex"), part_text.to_string());
    (db, main, part)
}

#[test]
fn graph_resolves_an_input_edge() {
    let (db, main, part) = main_part("\\input{part}\n", "hello\n");
    let graph = project_graph(&db);

    let out = graph.outgoing(&fpath(&db, main));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].to, fpath(&db, part));
    assert_eq!(out[0].kind, IncludeKind::Input);
    assert_eq!(graph.included_by(&fpath(&db, part)), &[fpath(&db, main)]);
    assert!(graph.unresolved().is_empty());
}

#[test]
fn body_edit_does_not_rebuild_graph() {
    // The firewall: editing part.tex's text changes its parse but not its
    // inclusion edges (it has none), so `include_edges` backdates and the
    // cross-file graph memo is reused.
    let (mut db, _main, part) = main_part("\\input{part}\n", "hello\n");
    let _ = project_graph(&db);

    db.clear_query_log();

    // Edit part's body only - still no include edges.
    db.set_file_text(part, "hello world\n");
    let _ = project_graph(&db);

    let counts = count_by_kind(&db.query_log());
    // part re-parses and its edges are recomputed (the text changed)...
    assert_eq!(counts.get(&QueryKind::IncludeEdges), Some(&1));
    // ...but the edges are unchanged, so the graph memo is reused.
    assert_eq!(
        counts.get(&QueryKind::ProjectGraph),
        None,
        "project graph must not rebuild on a body edit"
    );
}

#[test]
fn edge_change_rebuilds_graph() {
    // The complement: adding an `\input` changes main's edges, so the graph
    // *must* rebuild (the firewall doesn't over-cache).
    let (mut db, main, _part) = main_part("\\input{part}\n", "hello\n");
    let _ = project_graph(&db);

    db.clear_query_log();

    db.set_file_text(main, "\\input{part}\n\\input{extra}\n");
    let graph = project_graph(&db);

    let counts = count_by_kind(&db.query_log());
    assert_eq!(
        counts.get(&QueryKind::ProjectGraph),
        Some(&1),
        "project graph must rebuild when an edge changes"
    );
    // The new edge targets a non-member, so it lands in `unresolved`.
    assert_eq!(graph.unresolved().len(), 1);
    assert_eq!(graph.unresolved()[0].from, fpath(&db, main));
}

#[test]
fn resolved_labels_unions_across_the_include_graph() {
    // main.tex is the document root and `\input`s part.tex, which defines the
    // label `\ref`-ed from main - so the ref resolves cross-file.
    let (db, main, part) = main_part(
        "\\documentclass{article}\n\\input{part}\n\\ref{a}\n",
        "\\label{a}\n",
    );
    let resolved = resolved_labels(&db);

    assert!(resolved.is_defined(&fpath(&db, main), "a"));
    assert!(!resolved.is_defined(&fpath(&db, main), "missing"));
    // `\input{part}` resolves to an analyzed member, and main is a document root.
    assert!(resolved.is_closed(&fpath(&db, main)));
    assert!(resolved.is_root_component(&fpath(&db, part)));
}

#[test]
fn prose_edit_does_not_rebuild_resolved_labels() {
    // The label/reference firewalls together: a prose edit to part.tex changes its
    // semantic model (so `file_labels` and `file_refs` both re-execute) but neither
    // its `\label`-name set nor its `\ref`-key set - so both backdate and the
    // cross-file `resolved_labels` memo is reused.
    let (mut db, main, part) = main_part(
        "\\documentclass{article}\n\\input{part}\n\\ref{a}\n",
        "\\label{a}\\ref{a}\n",
    );
    let path = fpath(&db, main);
    let scopes = {
        let labels = resolved_labels(&db);
        assert!(labels.is_defined(&path, "a"));
        labels.scopes().clone()
    };

    db.clear_query_log();

    // The model changes (added prose) but the label set is still `{a}` and the ref
    // set is still `{a}`.
    db.set_file_text(part, "Prose.\n\\label{a}\\ref{a}\n");
    let labels = resolved_labels(&db);
    assert!(labels.is_defined(&path, "a"));
    assert!(std::sync::Arc::ptr_eq(&scopes, labels.scopes()));

    let counts = count_by_kind(&db.query_log());
    // part's label and ref sets are recomputed (its model changed)...
    assert_eq!(counts.get(&QueryKind::FileLabels), Some(&1));
    assert_eq!(counts.get(&QueryKind::FileRefs), Some(&1));
    // ...but both sets are unchanged, so the resolution memo is reused.
    assert_eq!(
        counts.get(&QueryKind::ResolvedLabels),
        None,
        "resolved labels must not rebuild when neither the label nor ref set changed"
    );
}

#[test]
fn ref_change_rebuilds_resolved_labels() {
    // The reference firewall's complement: adding a `\ref` changes part's ref set,
    // so the cross-file resolution *must* rebuild - `unreferenced-label` depends on
    // the cross-file reference union, so the memo cannot over-cache across it.
    let (mut db, main, part) = main_part(
        "\\documentclass{article}\n\\input{part}\n\\ref{a}\n",
        "\\label{a}\\label{b}\n",
    );
    assert!(!resolved_labels(&db).is_referenced(&fpath(&db, main), "b"));

    db.clear_query_log();

    // Adding `\ref{b}` to the part grows the scope's reference set.
    db.set_file_text(part, "\\label{a}\\label{b}\\ref{b}\n");
    let resolved = resolved_labels(&db);
    assert!(resolved.is_referenced(&fpath(&db, main), "b"));

    let counts = count_by_kind(&db.query_log());
    assert_eq!(counts.get(&QueryKind::FileRefs), Some(&1));
    assert_eq!(
        counts.get(&QueryKind::ResolvedLabels),
        Some(&1),
        "resolved labels must rebuild when a ref set changes"
    );
}

#[test]
fn glossary_key_set_survives_key_preserving_edit() {
    // The glossary firewall (`file_glossary_keys`): a `\gls` use edit re-runs the
    // projection (its semantic model changed) but the key set stays *equal*, so
    // salsa can backdate - the property glossary completion's per-member reads
    // rely on. Keys arrive sorted and deduped.
    let (mut db, main, _part) = main_part(
        "\\newacronym{fps}{FPS}{frames per second}\n\\newglossaryentry{ex}{name={x}}\n",
        "\\gls{fps}\n",
    );
    assert_eq!(db.file_glossary_keys(main), ["ex", "fps"]);

    db.set_file_text(
        main,
        "\\newacronym{fps}{FPS}{frames per second}\n\\newglossaryentry{ex}{name={x}}\n\\gls{ex}\n",
    );
    assert_eq!(db.file_glossary_keys(main), ["ex", "fps"]);
}

#[test]
fn label_change_rebuilds_resolved_labels() {
    // The complement: adding a `\label` changes part's label set, so the
    // cross-file resolution *must* rebuild (the firewall doesn't over-cache).
    let (mut db, main, part) = main_part(
        "\\documentclass{article}\n\\input{part}\n\\ref{a}\n",
        "\\label{a}\n",
    );
    assert!(!resolved_labels(&db).is_defined(&fpath(&db, main), "b"));

    db.clear_query_log();

    db.set_file_text(part, "\\label{a}\\label{b}\n");
    let resolved = resolved_labels(&db);
    assert!(resolved.is_defined(&fpath(&db, main), "b"));

    let counts = count_by_kind(&db.query_log());
    assert_eq!(
        counts.get(&QueryKind::ResolvedLabels),
        Some(&1),
        "resolved labels must rebuild when a label set changes"
    );
}

#[test]
fn resolved_citations_unions_referenced_bib_keys() {
    // main.tex is the document root and `\addbibresource`s refs.bib, which defines
    // the cite key `\cite`d from main - so the citation resolves cross-file.
    let (db, main, _bib) = main_bib(
        "\\documentclass{article}\n\\addbibresource{refs.bib}\n\\cite{knuth}\n",
        "@article{knuth, title={x}}\n",
    );
    let resolved = resolved_citations(&db);

    assert!(resolved.is_defined(&fpath(&db, main), "knuth"));
    assert!(!resolved.is_defined(&fpath(&db, main), "missing"));
    // The bib resource resolves to an analyzed member, and main is a document root.
    assert!(resolved.is_closed(&fpath(&db, main)));
    assert!(resolved.is_root_component(&fpath(&db, main)));
}

#[test]
fn resolved_citations_uses_published_bibliography_alias() {
    let mut db = IncrementalDatabase::default();
    let main = db.upsert_file(
        Path::new("/proj/main.tex"),
        "\\documentclass{article}\n\\bibliography{refs}\n\\cite{knuth}\n".to_string(),
    );
    let bib = db.upsert_file(
        Path::new("/shared/refs.bib"),
        "@article{knuth, title={x}}\n".to_string(),
    );
    assert!(db.set_bibliography_alias(Path::new("/proj/refs.bib"), Path::new("/shared/refs.bib")));

    let resolved = resolved_citations(&db);
    assert!(resolved.is_defined(&fpath(&db, main), "knuth"));
    assert!(resolved.is_closed(&fpath(&db, main)));
    assert_eq!(resolved.bib_definers(&fpath(&db, main)), &[fpath(&db, bib)]);
}

#[test]
fn cite_set_preserving_edit_does_not_rebuild_resolved_citations() {
    // The cite firewall: adding a `@string` to refs.bib changes its bib model (so
    // `file_cite_names` re-executes) but not its cite-key set - so `file_cite_names`
    // backdates and the cross-file `resolved_citations` memo is reused.
    let (mut db, main, bib) = main_bib(
        "\\documentclass{article}\n\\addbibresource{refs.bib}\n\\cite{knuth}\n",
        "@article{knuth, title={x}}\n",
    );
    let path = fpath(&db, main);
    assert!(resolved_citations(&db).is_defined(&path, "knuth"));

    db.clear_query_log();

    // The model changes (a new `@string` def) but the cite-key set is still `{knuth}`.
    db.set_file_text(bib, "@article{knuth, title={x}}\n@string{foo = \"bar\"}\n");
    assert!(resolved_citations(&db).is_defined(&path, "knuth"));

    let counts = count_by_kind(&db.query_log());
    // refs.bib's cite-key set is recomputed (its model changed)...
    assert_eq!(counts.get(&QueryKind::FileCiteNames), Some(&1));
    // ...but the set is unchanged, so the resolution memo is reused.
    assert_eq!(
        counts.get(&QueryKind::ResolvedCitations),
        None,
        "resolved citations must not rebuild when no cite-key set changed"
    );
}

#[test]
fn cite_key_change_rebuilds_resolved_citations() {
    // The complement: adding an entry changes refs.bib's cite-key set, so the
    // cross-file resolution *must* rebuild (the firewall doesn't over-cache).
    let (mut db, main, bib) = main_bib(
        "\\documentclass{article}\n\\addbibresource{refs.bib}\n\\cite{knuth}\n",
        "@article{knuth, title={x}}\n",
    );
    assert!(!resolved_citations(&db).is_defined(&fpath(&db, main), "lamport"));

    db.clear_query_log();

    db.set_file_text(
        bib,
        "@article{knuth, title={x}}\n@article{lamport, title={y}}\n",
    );
    let resolved = resolved_citations(&db);
    assert!(resolved.is_defined(&fpath(&db, main), "lamport"));

    let counts = count_by_kind(&db.query_log());
    assert_eq!(
        counts.get(&QueryKind::ResolvedCitations),
        Some(&1),
        "resolved citations must rebuild when a cite-key set changes"
    );
}

#[test]
fn namespace_indexes_reuse_independent_scopes_and_refresh_shared_sources() {
    let mut db = IncrementalDatabase::default();
    let add = |db: &mut IncrementalDatabase, path, text| {
        let file = db.upsert_file(Path::new(path), text);
        db.reparse_stage_edits(file, None);
        file
    };
    let source = "\\documentclass{article}\n\\input{../shared}\n\\addbibresource{../shared.bib}\n";
    let a = add(&mut db, "/proj/a/main.tex", source);
    let b = add(&mut db, "/proj/b/main.tex", source);
    let shared = add(&mut db, "/proj/shared.tex", "\\label{shared}\n");
    let bibliography = add(&mut db, "/proj/shared.bib", "@article{shared, title={x}}\n");
    let paths = [fpath(&db, a), fpath(&db, b)];
    for path in &paths {
        assert!(resolved_labels(&db).is_defined(path, "shared"));
        assert!(resolved_citations(&db).is_defined(path, "shared"));
    }

    // Opening another root can change the scope numbers. The two existing
    // indexes keep their identity, and only B sees its new local input.
    db.clear_query_log();
    add(&mut db, "/proj/00.tex", "\\documentclass{article}\n");
    add(&mut db, "/proj/b/local.tex", "\\label{local}\n");
    db.set_file_text(b, format!("{source}\\input{{local}}\n"));
    assert!(resolved_labels(&db).is_defined(&paths[0], "shared"));
    assert!(resolved_citations(&db).is_defined(&paths[0], "shared"));
    assert!(!db.query_log().iter().any(|entry| matches!(
        entry.kind,
        QueryKind::ResolvedLabels | QueryKind::ResolvedCitations
    )));
    assert!(resolved_labels(&db).is_defined(&paths[1], "local"));
    assert!(!resolved_labels(&db).is_defined(&paths[0], "local"));

    db.clear_query_log();
    db.set_file_text(shared, "\\label{updated}\n");
    db.set_file_text(bibliography, "@article{updated, title={x}}\n");
    for path in &paths {
        assert!(resolved_labels(&db).is_defined(path, "updated"));
        assert!(!resolved_labels(&db).is_defined(path, "shared"));
        assert!(resolved_citations(&db).is_defined(path, "UPDATED"));
        assert!(!resolved_citations(&db).is_defined(path, "shared"));
    }
    let counts = count_by_kind(&db.query_log());
    assert_eq!(counts.get(&QueryKind::ResolvedLabels), Some(&2));
    assert_eq!(counts.get(&QueryKind::ResolvedCitations), Some(&2));
}

#[test]
fn unrelated_package_load_keeps_signature_and_expl3_scopes_warm() {
    let (mut db, main, other) = main_part("\\usepackage{local}\n", "");
    let package = db.upsert_file(
        Path::new("/proj/local.sty"),
        "\\newcommand{\\localCommand}[1]{#1}\n",
    );
    db.reparse_stage_edits(package, None);
    {
        let snapshot = db.snapshot();
        assert!(
            snapshot
                .scope_signatures(main)
                .command("localCommand")
                .is_some()
        );
        let _ = snapshot.expl3_symbols(main);
    }

    db.clear_query_log();
    db.set_file_text(other, "\\usepackage{local}\n");
    let snapshot = db.snapshot();
    assert!(
        snapshot
            .scope_signatures(main)
            .command("localCommand")
            .is_some()
    );
    let _ = snapshot.expl3_symbols(main);
    let counts = count_by_kind(&db.query_log());
    assert_eq!(counts.get(&QueryKind::PackageGraph), Some(&1));
    assert_eq!(counts.get(&QueryKind::ScopeSignatures), None);
    assert_eq!(counts.get(&QueryKind::ScopeExpl3Symbols), None);
}

#[test]
fn unchanged_membership_reuses_graph_memo() {
    let (mut db, _main, part) = main_part("\\input{part}\n", "hello\n");
    let _ = project_graph(&db);

    db.clear_query_log();

    let same = db.upsert_file(Path::new("/proj/part.tex"), "hello\n".to_string());
    assert!(same == part);
    let _ = project_graph(&db);
    assert_eq!(
        count_by_kind(&db.query_log()).get(&QueryKind::ProjectGraph),
        None,
        "an unchanged membership must not rebuild the graph"
    );
}

#[test]
fn membership_changes_rebuild_the_single_project_memo() {
    let (mut db, main, _part) = main_part("\\input{part}\n", "hello\n");
    let _ = project_graph(&db);
    db.clear_query_log();

    let extra = db.upsert_file(Path::new("/proj/extra.tex"), "extra\n".to_string());
    let graph = project_graph(&db);
    assert!(graph.outgoing(&fpath(&db, main)).len() == 1);
    assert!(
        db.snapshot()
            .project_members()
            .iter()
            .any(|m| m.file == extra)
    );

    let counts = count_by_kind(&db.query_log());
    assert_eq!(
        counts.get(&QueryKind::WorkspaceProject),
        Some(&1),
        "membership changes must derive a new project value"
    );
    assert_eq!(
        counts.get(&QueryKind::ProjectGraph),
        Some(&1),
        "membership changes must rebuild the graph"
    );
}
