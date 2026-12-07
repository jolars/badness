//! Measure the LSP path from a `didChange` notification to a parse tree.
//!
//! The benchmark times four operations:
//!
//! 0. Allocate and copy the document to establish a reference cost.
//! 1. Upsert unchanged text to measure the staleness check.
//! 2. Splice, upsert, and stage the edit chain without requesting a parse.
//! 3. Run the same edit and request the parse.
//!
//! The two edit measurements alternate insertion and deletion so every
//! iteration changes text. Copy and write measurements are interleaved to
//! reduce the effect of load variation on their ratio. The direct reparse
//! benchmark in `benches/reparse.rs` isolates parser cost and checks the tier.
//!
//! ```bash
//! task bench:keystroke
//! task bench:keystroke-gate
//! BADNESS_BENCH_DOC=phd_dissertation.tex cargo bench --bench keystroke
//! ```
//!
//! - `BADNESS_BENCH_DOC` selects a document under `benches/documents/`.
//! - `BADNESS_BENCH_SITE` selects `word` (default), `verbatim`, or `decline`.
//! - `BADNESS_BENCH_TARGET_MS` sets the timing budget per row (default 500 ms).
//! - `BADNESS_BENCH_OUTPUT_JSON` sets the path for a machine-readable report.
//! - `BADNESS_BENCH_ASSERT=1` enables regression checks. Run those on an idle
//!   system because contention can affect memory copies and writes differently.

use std::env;
use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use badness_dev::incremental::{IncrementalDatabase, IncrementalDb};
use badness_dev::lsp::apply_content_changes;
use badness_dev::text::{PositionEncoding, TextBuffer};
use lsp_types::{Position, Range, TextDocumentContentChangeEvent};
use serde::Serialize;

mod sites;

use sites::{DOCUMENTS, Site, check_corpus, check_site_pin, load_document, prepare};

/// The encoding an LSP client negotiates by default, and so the one the live
/// buffer's [`LineIndex`](badness_dev::text::LineIndex) is built in.
const UTF16: PositionEncoding = PositionEncoding::Utf16;

fn handoff(live: &TextBuffer) -> Arc<str> {
    live.text_arc()
}

/// An odd sample count makes the median an observed block. The median
/// reduces the impact of interruptions during an individual block.
const BLOCKS: usize = 9;

/// Probe to fill approximately the same time budget for each row, even
/// when document sizes and operations differ by orders of magnitude.
fn block_iters<T>(target: Duration, f: &mut impl FnMut() -> T) -> usize {
    let probe = 5;
    let start = Instant::now();
    for _ in 0..probe {
        black_box(f());
    }
    let per_iter = start.elapsed().as_nanos() as f64 / probe as f64;
    let block_budget = target.as_nanos() as f64 / BLOCKS as f64;
    if per_iter > 0.0 {
        ((block_budget / per_iter) as usize).clamp(3, 5_000_000)
    } else {
        5_000_000
    }
}

/// Warm the allocator and caches for a full block before timing.
fn warm<T>(iters: usize, f: &mut impl FnMut() -> T) {
    for _ in 0..iters {
        black_box(f());
    }
}

/// One timed block, in nanoseconds per iteration.
fn block<T>(iters: usize, f: &mut impl FnMut() -> T) -> f64 {
    let start = Instant::now();
    for _ in 0..iters {
        black_box(f());
    }
    start.elapsed().as_nanos() as f64 / iters as f64
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

/// Time one row, returning its median block in nanoseconds per iteration.
fn time<T>(target: Duration, mut f: impl FnMut() -> T) -> f64 {
    let iters = block_iters(target, &mut f);
    warm(iters, &mut f);
    median((0..BLOCKS).map(|_| block(iters, &mut f)).collect())
}

/// Interleave the measurements so load drift affects both sides of each
/// pair. Report the median of the paired ratios along with both medians.
fn time_ratio<A, B>(
    target: Duration,
    mut numerator: impl FnMut() -> A,
    mut denominator: impl FnMut() -> B,
) -> (f64, f64, f64) {
    let n_iters = block_iters(target, &mut numerator);
    let d_iters = block_iters(target, &mut denominator);
    warm(n_iters, &mut numerator);
    warm(d_iters, &mut denominator);

    let mut numerators = Vec::with_capacity(BLOCKS);
    let mut denominators = Vec::with_capacity(BLOCKS);
    let mut ratios = Vec::with_capacity(BLOCKS);
    for _ in 0..BLOCKS {
        let n = block(n_iters, &mut numerator);
        let d = block(d_iters, &mut denominator);
        numerators.push(n);
        denominators.push(d);
        ratios.push(n / d.max(f64::EPSILON));
    }
    (median(numerators), median(denominators), median(ratios))
}

fn format_ns(ns: f64) -> String {
    if ns < 1_000.0 {
        format!("{ns:>9.0} ns")
    } else if ns < 1_000_000.0 {
        format!("{:>9.2} us", ns / 1_000.0)
    } else {
        format!("{:>9.3} ms", ns / 1_000_000.0)
    }
}

fn row(name: &str, ns: f64) {
    println!("  {name:<40}{}", format_ns(ns));
}

#[derive(Debug, Clone, Serialize)]
struct DocumentResult {
    name: String,
    /// Which keystroke this row measured ([`Site`]). A report that does not say is
    /// not comparable with another: the two sites reach different reparse tiers.
    site: &'static str,
    size_bytes: usize,
    line_count: usize,
    /// Row 0: one allocation and one linear copy of the document - the reference
    /// the write phase is read against, not a stage of the pipeline.
    text_copy_ns: f64,
    /// Row 1: a no-op upsert (the staleness guard alone).
    noop_upsert_ns: f64,
    /// Row 2: splice + upsert, no parse demanded.
    write_phase_ns: f64,
    /// Row 2 as a multiple of row 0 - the write-phase contract's number.
    ///
    /// Not `write_phase_ns / text_copy_ns`: the two rows are measured interleaved
    /// and this is the median of the *per-block* ratios, which is what keeps a
    /// drift between blocks common-mode instead of landing in the quotient.
    write_copies: f64,
    /// Row 3: row 2 plus the parse the keystroke triggers.
    end_to_end_ns: f64,
}

#[derive(Debug, Serialize)]
struct Report {
    schema_version: u32,
    documents: Vec<DocumentResult>,
}

fn bench_document(name: &str, text: &str, target: Duration, site: Site) -> DocumentResult {
    let (prepared, at) = prepare(text, site);
    let text = prepared.as_str();

    println!("\n{}", "=".repeat(64));
    println!(
        "{name}  ({} bytes, {} lines, {} site)",
        text.len(),
        text.lines().count(),
        site.name(),
    );
    println!("{}", "=".repeat(64));

    // Report the pinned edit offset because moving it can select a different
    // reparse tier and change the workload.
    println!(
        "edit site: byte {at} ({:.0}% in) — …{}…",
        at as f64 / text.len() as f64 * 100.0,
        text[at.saturating_sub(24)..(at + 24).min(text.len())].replace('\n', "\\n"),
    );
    let mut live = Arc::new(TextBuffer::new(text, UTF16));
    let (line, character) = live.line_index().position(at);
    let position = Position::new(line, character);
    let typed = site.typed();
    let insert = vec![TextDocumentContentChangeEvent {
        range: Some(Range::new(position, position)),
        range_length: None,
        text: typed.to_owned(),
    }];
    let (typed_lines, typed_last) = {
        let mut lines = typed.split('\n');
        let first = lines.next().unwrap_or_default();
        let mut count = 0u32;
        let mut last = first.chars().count() as u32;
        for line in lines {
            count += 1;
            last = line.chars().count() as u32;
        }
        (count, last)
    };
    let after_typed = if typed_lines == 0 {
        Position::new(position.line, position.character + typed_last)
    } else {
        Position::new(position.line + typed_lines, typed_last)
    };
    let delete = vec![TextDocumentContentChangeEvent {
        range: Some(Range::new(position, after_typed)),
        range_length: None,
        text: String::new(),
    }];

    let mut db = IncrementalDatabase::default();
    let path = PathBuf::from("/bench/keystroke.tex");
    let file = db.upsert_file(&path, handoff(&live));
    black_box(db.parsed_tree(file));

    let noop = time(target, || black_box(db.upsert_file(&path, handoff(&live))));

    // Compare write time against a linear copy to catch regressions that
    // would leave scaling between document sizes unchanged. Alternate
    // insertion and deletion to give Salsa a new revision each time.
    let mut flip = false;
    let (write, copy, copies) = time_ratio(
        target,
        || {
            flip = !flip;
            let batch = if flip { insert.clone() } else { delete.clone() };
            let edits = apply_content_changes(&mut live, batch);
            let file = db.upsert_file(&path, handoff(&live));
            // Include the cost of staging edits for incremental reparse.
            db.reparse_stage_edits(file, edits);
            file
        },
        || black_box(Arc::<str>::from(text)),
    );

    row("text copy (reference)", copy);
    row("upsert, text unchanged", noop);
    row("splice + upsert (write phase)", write);
    println!("  {:<40}{copies:>9.2} copies", "  as document copies");

    // Restore the initial buffer and parse so the next row starts from
    // the same state regardless of the previous row's iteration count.
    live = Arc::new(TextBuffer::new(text, UTF16));
    let file = db.upsert_file(&path, handoff(&live));
    db.reparse_stage_edits(file, None);
    black_box(db.parsed_tree(file));

    let mut flip = false;
    let end_to_end = time(target, || {
        flip = !flip;
        let batch = if flip { insert.clone() } else { delete.clone() };
        let edits = apply_content_changes(&mut live, batch);
        let file = db.upsert_file(&path, handoff(&live));
        db.reparse_stage_edits(file, edits);
        black_box(db.parsed_tree(file))
    });
    row("keystroke end-to-end (parse included)", end_to_end);

    DocumentResult {
        name: name.to_owned(),
        site: site.name(),
        size_bytes: text.len(),
        line_count: text.lines().count(),
        text_copy_ns: copy,
        noop_upsert_ns: noop,
        write_phase_ns: write,
        write_copies: copies,
        end_to_end_ns: end_to_end,
    }
}

/// Skip ratio checks when a small absolute timing change would dominate.
const MIN_ABSOLUTE_US: f64 = 2.0;

/// The pair every scaling ratio is taken between, an order of magnitude apart.
const SCALE_FROM: &str = "masters_dissertation.tex";
const SCALE_TO: &str = "phd_dissertation.tex";

/// `phd_dissertation.tex` over `masters_dissertation.tex`, from the pinned sizes
/// [`sites::DOCUMENTS`] asserts. Named because [`NOOP_MAX_SCALING`] is stated as a
/// multiple of it rather than as a bare number - a ceiling that does not say what
/// shape it expects cannot be read later.
const SCALE_BYTES: f64 = 730369.0 / 95383.0;

/// The shared-text staleness check compares pointers, so its cost should
/// stay flat as the document grows. Allow for cache effects.
const NOOP_MAX_SCALING: f64 = 2.5;

/// Compare how write time and copy time scale between documents. The
/// copy measures the cost of a linear pass on the same cache hierarchy.
const WRITE_MAX_COPIES_SCALING: f64 = 1.6;

/// Compare the write phase to the cost of copying the document. This
/// catches extra full-document passes even if the scaling ratio stays flat.
/// Small documents are dominated by fixed costs, so the check covers only
/// the two largest documents.
const WRITE_MAX_COPIES: [(&str, f64); 2] = [
    ("masters_dissertation.tex", 3.2),
    ("phd_dissertation.tex", 2.9),
];

fn row_us(
    documents: &[DocumentResult],
    name: &str,
    pick: fn(&DocumentResult) -> f64,
) -> Option<f64> {
    documents
        .iter()
        .find(|d| d.name == name)
        .map(|d| pick(d) / 1_000.0)
}

/// A waived check is reported separately so a noisy measurement cannot
/// appear to have passed a regression check.
#[derive(PartialEq, Eq)]
enum Verdict {
    Ok,
    Waived,
    Fail,
}

impl Verdict {
    /// `held` is the contract; `waived` is the escape that means it was never
    /// really asked.
    fn of(held: bool, waived: bool) -> Self {
        match (held, waived) {
            (true, _) => Verdict::Ok,
            (false, true) => Verdict::Waived,
            (false, false) => Verdict::Fail,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Verdict::Ok => "ok    ",
            Verdict::Waived => "waived",
            Verdict::Fail => "FAIL  ",
        }
    }
}

/// Check the measured rows against their contracts, printing every check with its
/// margin so drift is visible well before it fails.
///
/// Returns every failure rather than stopping at the first, so one run says
/// everything that moved.
fn check_expectations(documents: &[DocumentResult]) -> Vec<String> {
    let mut checks: Vec<(Verdict, String)> = Vec::new();

    println!("\nThresholds");
    println!("{}", "=".repeat(64));

    let scaling = |pick: fn(&DocumentResult) -> f64| {
        row_us(documents, SCALE_FROM, pick).zip(row_us(documents, SCALE_TO, pick))
    };

    if let Some((from, to)) = scaling(|d| d.noop_upsert_ns) {
        let ratio = to / from.max(f64::EPSILON);
        checks.push((
            Verdict::of(ratio <= NOOP_MAX_SCALING, to <= MIN_ABSOLUTE_US),
            format!(
                "noop upsert: {SCALE_FROM} -> {SCALE_TO} scaling {ratio:.2}x <= \
                 {NOOP_MAX_SCALING:.2}x ({SCALE_BYTES:.1}x the bytes) or {to:.1} us <= \
                 {MIN_ABSOLUTE_US:.0} us"
            ),
        ));
    }

    let copies_of = |name: &str| {
        documents
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.write_copies)
    };
    if let (Some(from), Some(to), Some(to_us)) = (
        copies_of(SCALE_FROM),
        copies_of(SCALE_TO),
        row_us(documents, SCALE_TO, |d| d.write_phase_ns),
    ) {
        let ratio = to / from.max(f64::EPSILON);
        checks.push((
            Verdict::of(ratio <= WRITE_MAX_COPIES_SCALING, to_us <= MIN_ABSOLUTE_US),
            format!(
                "write phase: {SCALE_FROM} -> {SCALE_TO} costs {ratio:.2}x the document \
                 copies ({from:.2} -> {to:.2}) <= {WRITE_MAX_COPIES_SCALING:.2}x \
                 or {to_us:.1} us <= {MIN_ABSOLUTE_US:.0} us"
            ),
        ));
    }

    let mut copies_waived = 0usize;
    for (name, max) in WRITE_MAX_COPIES {
        let (Some(write), Some(copies)) = (
            row_us(documents, name, |d| d.write_phase_ns),
            documents
                .iter()
                .find(|d| d.name == name)
                .map(|d| d.write_copies),
        ) else {
            checks.push((
                Verdict::Fail,
                format!("{name}: declared a ceiling but never ran"),
            ));
            continue;
        };
        let verdict = Verdict::of(copies <= max, write <= MIN_ABSOLUTE_US);
        if verdict == Verdict::Waived {
            copies_waived += 1;
        }
        checks.push((
            verdict,
            format!(
                "{name}: write phase is {copies:.2} document copies <= {max:.2} \
                 or {write:.1} us <= {MIN_ABSOLUTE_US:.0} us"
            ),
        ));
    }
    // Require at least one measured write ratio so the check cannot pass
    // with every case waived.
    if copies_waived == WRITE_MAX_COPIES.len() {
        checks.push((
            Verdict::Fail,
            format!(
                "every write-phase copies ceiling was waived under \
                 {MIN_ABSOLUTE_US:.0} us: this run checked nothing"
            ),
        ));
    }

    let mut failures = Vec::new();
    for (verdict, description) in checks {
        println!("  {} {description}", verdict.label());
        if verdict == Verdict::Fail {
            failures.push(description);
        }
    }
    failures
}

fn main() {
    println!("badness keystroke pipeline bench (didChange -> upsert -> parse)");

    let target = Duration::from_millis(
        env::var("BADNESS_BENCH_TARGET_MS")
            .ok()
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(500),
    );

    // Off by default, so a run that only wants the numbers stays a measurement and
    // never fails the shell it was typed into.
    let assert_mode = matches!(
        env::var("BADNESS_BENCH_ASSERT").as_deref(),
        Ok("1") | Ok("true")
    );

    // The same size gradient the formatter bench uses: small.tex is committed
    // (zero-network), the rest come from benches/documents/download.sh and are
    // skipped with a note when absent.
    let site = Site::from_env();

    let single = env::var("BADNESS_BENCH_DOC").ok();
    if assert_mode && single.is_some() {
        eprintln!(
            "BADNESS_BENCH_ASSERT=1 cannot run with BADNESS_BENCH_DOC: every contract is a \
             ratio between two documents from the same run."
        );
        std::process::exit(1);
    }

    if assert_mode {
        let missing = check_corpus();
        if !missing.is_empty() {
            eprintln!("BADNESS_BENCH_ASSERT=1 needs the pinned corpus:");
            for entry in &missing {
                eprintln!("  {entry}");
            }
            eprintln!("Run `task bench:download`.");
            std::process::exit(1);
        }
    }

    let names: Vec<String> = match single {
        Some(doc) => vec![doc],
        None => DOCUMENTS.iter().map(|d| d.name.to_owned()).collect(),
    };

    let mut documents = Vec::new();
    let mut failures = Vec::new();
    for name in &names {
        match load_document(name) {
            Some(text) => {
                // Verify the site before timing because a relocated edit can reach a
                // different reparse tier.
                if assert_mode {
                    let (prepared, at) = prepare(&text, site);
                    if let Some(problem) = check_site_pin(name, &prepared, at, site) {
                        failures.push(problem);
                    }
                }
                documents.push(bench_document(name, &text, target, site));
            }
            None => println!("\n{name}: not found — run `task bench:download`, skipping"),
        }
    }

    // Written before the verdict: a failing gate is exactly when the numbers are
    // worth keeping.
    if let Ok(path) = env::var("BADNESS_BENCH_OUTPUT_JSON") {
        let report = Report {
            schema_version: 4,
            documents: documents.clone(),
        };
        match serde_json::to_string_pretty(&report) {
            Ok(json) => match fs::write(&path, json) {
                Ok(()) => println!("\nwrote {path}"),
                Err(e) => eprintln!("\ncould not write {path}: {e}"),
            },
            Err(e) => eprintln!("\ncould not serialize report: {e}"),
        }
    }

    if assert_mode {
        failures.extend(check_expectations(&documents));
        if !failures.is_empty() {
            eprintln!("\n{} contract violation(s):", failures.len());
            for failure in &failures {
                eprintln!("  {failure}");
            }
            std::process::exit(1);
        }
        println!("\nall contracts held");
    }
}
