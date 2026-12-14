//! Measure incremental reparsing and check which tier handled each edit.
//!
//! Call [`reparse`] directly to isolate parser cost from the LSP write path.
//! Each case checks its exact tier or fallback so a change in the path being
//! measured cannot masquerade as a speedup. Decline cases share the word edit
//! offset to isolate the cost of trying and declining a splice.
//!
//! ```bash
//! cargo bench --bench reparse
//! task bench:reparse-gate
//! ```
//!
//! Each case is compared with a full parse before timing because the
//! parser's equivalence check runs only in debug builds.
//!
//! - `BADNESS_BENCH_TARGET_MS` sets the timing budget (default 500 ms).
//! - `BADNESS_BENCH_CASE` selects cases by substring for an isolated run.
//!   Regression checks require the full case set.
//! - `BADNESS_BENCH_OUTPUT_JSON` sets the path for a machine-readable report.
//! - `BADNESS_BENCH_ASSERT=1` enables regression checks.

use std::env;
use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant};

use badness_parser::declarations::ResolvedDeclarations;
use badness_parser::syntax::SyntaxNode;
use badness_parser::unstable::{
    Edit, ReparseBase, ReparseTier, fingerprint, parse_with_declarations_resolved, reparse,
};
use serde::Serialize;

mod sites;

use sites::{DOCUMENTS, Site, check_corpus, config, load_document, prepare};

/// Require a splice to beat a full parse even when the case has no
/// stronger speedup requirement.
const MIN_SPEEDUP_CEILING: f64 = 0.95;

/// Limit the work spent declining a splice. A declined edit pays this
/// cost in addition to its full parse.
const MAX_BAIL_RATIO: f64 = 0.20;

/// Allow small absolute regressions where cheap baselines make ratios noisy.
const MAX_ABSOLUTE_OVERHEAD_US: f64 = 20.0;

/// How many blocks [`time_us`] takes the median of.
///
/// Odd, so the median is a measured block rather than the mean of two.
const BLOCKS: usize = 9;

/// What a case must do, beside taking time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    /// The edit must splice, and must reach exactly this tier.
    Splices(ReparseTier),
    /// The edit must decline, and pay no more than [`MAX_BAIL_RATIO`] to do it.
    Declines,
}

/// A case's required path and optional speedup, checked when
/// `BADNESS_BENCH_ASSERT=1`.
#[derive(Clone, Copy)]
struct Expect {
    outcome: Outcome,
    /// Floor on the speedup over a full parse, where the case is a speed *claim*
    /// and not only a guard against regression.
    min_speedup: Option<f64>,
    /// Override the default ceiling for a case with known overhead. Print
    /// the reason with the results so reviewers can see the exemption.
    ceiling: Option<(f64, &'static str)>,
}

impl Expect {
    fn splices(tier: ReparseTier) -> Self {
        Self {
            outcome: Outcome::Splices(tier),
            min_speedup: None,
            ceiling: None,
        }
    }

    fn declines() -> Self {
        Self {
            outcome: Outcome::Declines,
            min_speedup: None,
            ceiling: None,
        }
    }

    fn min_speedup(mut self, min: f64) -> Self {
        self.min_speedup = Some(min);
        self
    }

    #[allow(dead_code)]
    fn ceiling(mut self, ceiling: f64, reason: &'static str) -> Self {
        self.ceiling = Some((ceiling, reason));
        self
    }
}

/// Minimum speedup over a full parse. The floors grow with document size
/// because leaf reparsing avoids rebuilding the rest of the tree.
const FLOORS: [(&str, Site, f64); 8] = [
    ("small.tex", Site::Word, 16.5),
    ("small.tex", Site::Verbatim, 9.5),
    ("cv.tex", Site::Word, 32.0),
    ("cv.tex", Site::Verbatim, 19.5),
    ("masters_dissertation.tex", Site::Word, 149.0),
    ("masters_dissertation.tex", Site::Verbatim, 125.0),
    ("phd_dissertation.tex", Site::Word, 560.0),
    ("phd_dissertation.tex", Site::Verbatim, 520.0),
];

const DTX_DOCUMENT: &str = "phase65-inline.dtx";
const DTX_INLINE_TEXT: &str = r"% \section{Phase 6.5 benchmark fixture}
The incremental reparse benchmark needs one dtx document so token tier dtx changes
move a measured row instead of only corpus splice tallies.
This line is deliberately plain prose with many letters so the word site stays in
a WORD leaf under both a full parse and a splice.
%    \begin{macrocode}
\ExplSyntaxOn
\cs_new:Npn \phase_six_five_fixture:n #1 {#1}
\ExplSyntaxOff
%    \end{macrocode}
This trailing prose line keeps the pinned word site in ordinary letters after the
macrocode chunk so the benchmark times a documented dtx word splice.
";
const DTX_FLOOR_WORD: f64 = 3.8;
const REGION_FLOOR_WORDS: f64 = 14.5;
const REGION_FLOOR_SEAM: f64 = 10.5;
/// `(document, partition-preserving floor, shape-changing floor)`.
const MATH_FLOORS: [(&str, f64, f64); 4] = [
    ("small.tex", 36.0, 3.8),
    ("cv.tex", 120.0, 13.0),
    ("masters_dissertation.tex", 950.0, 220.0),
    ("phd_dissertation.tex", 12_200.0, 2_390.0),
];

struct Case {
    id: String,
    document: &'static str,
    site: Site,
    edit: CaseEdit,
    config: badness_parser::parser::LexConfig,
    expect: Expect,
}

#[derive(Clone, Copy)]
enum CaseEdit {
    Site,
    MathWord,
    MathShape,
    RegionWords,
    RegionSeam,
    ProseSplit,
    ProseJoin,
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for document in &DOCUMENTS {
        for (site, tier) in [
            (Site::Word, ReparseTier::Token),
            (Site::Verbatim, ReparseTier::Verbatim),
        ] {
            let floor = FLOORS
                .iter()
                .find(|(name, s, _)| *name == document.name && *s == site)
                .map(|(_, _, floor)| *floor)
                .unwrap_or(0.0);
            let mut expect = Expect::splices(tier);
            if floor > 0.0 {
                expect = expect.min_speedup(floor);
            }
            cases.push(Case {
                id: format!("{}/{}", document.name, site.name()),
                document: document.name,
                site,
                edit: CaseEdit::Site,
                config: config(),
                expect,
            });
        }
        cases.push(Case {
            id: format!("{}/{}", document.name, Site::Decline.name()),
            document: document.name,
            site: Site::Decline,
            edit: CaseEdit::Site,
            config: config(),
            expect: Expect::declines(),
        });
        for (name, edit, tier) in [
            ("math-word", CaseEdit::MathWord, ReparseTier::Token),
            ("math-shape", CaseEdit::MathShape, ReparseTier::Math),
        ] {
            let floors = MATH_FLOORS
                .iter()
                .find(|(candidate, _, _)| *candidate == document.name)
                .expect("every benchmark document has math floors");
            let floor = match edit {
                CaseEdit::MathWord => floors.1,
                CaseEdit::MathShape => floors.2,
                _ => unreachable!(),
            };
            cases.push(Case {
                id: format!("{}/{name}", document.name),
                document: document.name,
                site: Site::Word,
                edit,
                config: config(),
                expect: Expect::splices(tier).min_speedup(floor),
            });
        }
    }
    cases.push(Case {
        id: format!("{}/{}", DTX_DOCUMENT, Site::Word.name()),
        document: DTX_DOCUMENT,
        site: Site::Word,
        edit: CaseEdit::Site,
        config: badness_parser::parser::LexConfig::default().with_dtx(true),
        expect: Expect::splices(ReparseTier::Token).min_speedup(DTX_FLOOR_WORD),
    });
    for (name, edit, floor) in [
        ("region-words", CaseEdit::RegionWords, REGION_FLOOR_WORDS),
        ("region-seam", CaseEdit::RegionSeam, REGION_FLOOR_SEAM),
    ] {
        cases.push(Case {
            id: format!("small.tex/{name}"),
            document: "small.tex",
            site: Site::Word,
            edit,
            config: config(),
            expect: Expect::splices(ReparseTier::Region).min_speedup(floor),
        });
    }
    for (name, edit) in [
        ("prose-split", CaseEdit::ProseSplit),
        ("prose-join", CaseEdit::ProseJoin),
    ] {
        let document = "phd_dissertation.tex";
        cases.push(Case {
            id: format!("{document}/{name}"),
            document,
            site: Site::Word,
            edit,
            config: config(),
            expect: Expect::splices(ReparseTier::Region).min_speedup(800.0),
        });
    }
    cases
}

fn prepare_case(text: &str, case: &Case) -> (String, Edit, &'static str, usize) {
    match case.edit {
        CaseEdit::Site => {
            let (prepared, at) = prepare(text, case.site);
            let edit = Edit {
                range: at..at,
                insert: case.site.typed().to_owned(),
            };
            (prepared, edit, case.site.name(), at)
        }
        CaseEdit::MathWord | CaseEdit::MathShape => {
            const MATH: &str = "Benchmark math $alphabet + x^23_i$.\n\n";
            let mut prepared = String::with_capacity(text.len() + MATH.len());
            prepared.push_str(MATH);
            prepared.push_str(text);
            match case.edit {
                CaseEdit::MathWord => {
                    let at = MATH.find("alphabet").expect("fixture") + 3;
                    (
                        prepared,
                        Edit {
                            range: at..at,
                            insert: "z".to_owned(),
                        },
                        "math-word",
                        at,
                    )
                }
                CaseEdit::MathShape => {
                    let at = MATH.find('3').expect("fixture") + 1;
                    (
                        prepared,
                        Edit {
                            range: at..at,
                            insert: "z".to_owned(),
                        },
                        "math-shape",
                        at,
                    )
                }
                _ => unreachable!(),
            }
        }
        CaseEdit::RegionWords | CaseEdit::RegionSeam => {
            const FIRST: &str = "First benchmark paragraph.\n\n";
            const SECOND: &str = "alpha beta gamma delta.\n\n";
            let anchor = FIRST.len();
            let mut prepared = String::with_capacity(text.len() + FIRST.len() + SECOND.len());
            prepared.push_str(FIRST);
            prepared.push_str(SECOND);
            prepared.push_str(text);
            match case.edit {
                CaseEdit::RegionWords => {
                    let at = anchor;
                    (
                        prepared,
                        Edit {
                            range: at..at + "alpha beta".len(),
                            insert: "better prose".to_owned(),
                        },
                        "region-words",
                        at,
                    )
                }
                CaseEdit::RegionSeam => {
                    // Replace the blank line between the two injected paragraphs
                    // with one space, merging them.
                    let at = FIRST.len() - 2;
                    (
                        prepared,
                        Edit {
                            range: at..at + 2,
                            insert: " ".to_owned(),
                        },
                        "region-seam",
                        at,
                    )
                }
                _ => unreachable!(),
            }
        }
        CaseEdit::ProseSplit | CaseEdit::ProseJoin => {
            // Exercise a real paragraph under the dissertation's document environment.
            let word = text
                .find("growing number of parameters simultaneously")
                .expect("dissertation prose site")
                + "growing ".len();
            let (edit, name) = match case.edit {
                CaseEdit::ProseSplit => (
                    Edit {
                        range: word + 2..word + 2,
                        insert: " ".to_owned(),
                    },
                    "prose-split",
                ),
                CaseEdit::ProseJoin => (
                    Edit {
                        range: word + "number".len()..word + "number ".len(),
                        insert: String::new(),
                    },
                    "prose-join",
                ),
                _ => unreachable!(),
            };
            let at = edit.range.start;
            (text.to_owned(), edit, name, at)
        }
    }
}

fn load_case_document(case: &Case) -> Option<String> {
    if case.document == DTX_DOCUMENT {
        Some(DTX_INLINE_TEXT.to_owned())
    } else {
        load_document(case.document)
    }
}

fn check_site_pin_for_case(case: &Case, text: &str, at: usize) -> Option<String> {
    let declared = ResolvedDeclarations::default();
    let parse = parse_with_declarations_resolved(text, case.config, &declared).0;
    let root = parse.syntax();
    let offset = rowan::TextSize::try_from(at).ok()?;
    let expected = case.site.expected_leaf();
    let found: Vec<_> = root.token_at_offset(offset).map(|t| t.kind()).collect();
    if found.contains(&expected) {
        return None;
    }
    Some(format!(
        "{}/{}: byte {at} is in {found:?}, expected a {expected:?} — the site relocated or the fixture drifted",
        case.document,
        case.site.name(),
    ))
}

/// Equalize allocator warmup across cases using the largest document.
fn prewarm(target: Duration) {
    let Some(text) = DOCUMENTS
        .iter()
        .max_by_key(|d| d.bytes)
        .and_then(|d| load_document(d.name))
    else {
        return;
    };
    let declared = ResolvedDeclarations::default();
    // Hold a base parse alive across the loop, as a real case does: it is the
    // resident tree that keeps the heap's top from being trimmed away.
    let (base_parse, _ctx) = parse_with_declarations_resolved(&text, config(), &declared);
    let deadline = Instant::now() + target;
    while Instant::now() < deadline {
        black_box(parse_with_declarations_resolved(&text, config(), &declared));
    }
    black_box(&base_parse);
}

/// Return the median cost per iteration in microseconds. The median
/// reduces the effect of scheduling interruptions during a block.
fn time_us<T>(target: Duration, mut f: impl FnMut() -> T) -> f64 {
    let probe = 5;
    let start = Instant::now();
    for _ in 0..probe {
        black_box(f());
    }
    let per_iter = start.elapsed().as_nanos() as f64 / probe as f64;

    let block_budget = target.as_nanos() as f64 / BLOCKS as f64;
    let iters = if per_iter > 0.0 {
        ((block_budget / per_iter) as usize).clamp(3, 200_000)
    } else {
        200_000
    };

    // Warm the allocator for at least one full block. Probe iterations
    // alone leave allocation costs sensitive to which case runs first.
    let warm = Instant::now();
    let mut warmed = 0usize;
    while warmed < iters || warm.elapsed() < target {
        black_box(f());
        warmed += 1;
    }

    let mut blocks = Vec::with_capacity(BLOCKS);
    for _ in 0..BLOCKS {
        let start = Instant::now();
        for _ in 0..iters {
            black_box(f());
        }
        blocks.push(start.elapsed().as_nanos() as f64 / iters as f64 / 1_000.0);
    }
    blocks.sort_by(f64::total_cmp);
    blocks[BLOCKS / 2]
}

#[derive(Debug, Clone, Serialize)]
struct CaseResult {
    id: String,
    document: String,
    site: &'static str,
    bytes: usize,
    /// The byte offset the edit was applied at, so a report says which keystroke
    /// it timed and two reports are comparable.
    at: usize,
    /// The tier that answered, or `null` for a decline.
    tier: Option<String>,
    reparse_us: f64,
    full_parse_us: f64,
    /// `full_parse_us / reparse_us`. Meaningful for a splice; for a decline the
    /// interesting number is its reciprocal, the bail ratio.
    speedup: f64,
}

#[derive(Debug, Serialize)]
struct Report {
    schema_version: u32,
    cases: Vec<CaseResult>,
}

fn format_us(us: f64) -> String {
    if us < 1_000.0 {
        format!("{us:>9.2} us")
    } else {
        format!("{:>9.3} ms", us / 1_000.0)
    }
}

/// Run one case: verify it, then measure it.
///
/// Returns the result and, if the untimed verification failed, the description of
/// how. Verification runs first and unconditionally: `cargo bench` is a release
/// build, so the parser's own debug oracle is compiled out and this is the only
/// thing standing between the gate and certifying a fast wrong answer.
fn run_case(case: &Case, text: &str, target: Duration) -> (CaseResult, Vec<String>) {
    let mut problems = Vec::new();
    let (prepared, edit, site_name, at) = prepare_case(text, case);
    let declared = ResolvedDeclarations::default();
    let (base_parse, ctx) = parse_with_declarations_resolved(&prepared, case.config, &declared);
    let base = ReparseBase::from_parts(
        &prepared,
        base_parse.green(),
        base_parse.errors(),
        &ctx,
        case.config,
        &declared,
    );

    let new_text = edit.apply(&prepared);

    let reparsed = reparse(&base, &edit, &new_text);
    let tier = reparsed.as_ref().map(|r| r.tier);

    match (case.expect.outcome, tier) {
        (Outcome::Splices(want), Some(got)) if want == got => {}
        (Outcome::Splices(want), Some(got)) => {
            problems.push(format!("{}: reached {got:?}, declared {want:?}", case.id))
        }
        (Outcome::Splices(want), None) => problems.push(format!(
            "{}: declined, declared {want:?} — the guard that refused it is either \
             wrong or newly stricter, and either way this case has stopped measuring \
             the tier it names",
            case.id
        )),
        (Outcome::Declines, Some(got)) => problems.push(format!(
            "{}: spliced at {got:?}, declared a decline — a tier grew to claim this \
             edit, which may be good news, but the gate's fallback case is gone",
            case.id
        )),
        (Outcome::Declines, None) => {}
    }

    // The invariant, checked here because the in-crate oracle is compiled out of a
    // release build and this bench only ever runs in one.
    if let Some(result) = &reparsed {
        let full = parse_with_declarations_resolved(&new_text, case.config, &declared).0;
        let spliced = SyntaxNode::new_root(result.green.clone());
        if fingerprint(&spliced) != fingerprint(&full.syntax()) {
            problems.push(format!(
                "{}: spliced tree diverged from a full parse",
                case.id
            ));
        }
        if result.errors != full.errors() {
            problems.push(format!(
                "{}: spliced errors diverged from a full parse",
                case.id
            ));
        }
        if spliced.to_string() != new_text {
            problems.push(format!("{}: spliced tree is not lossless", case.id));
        }
    }

    let reparse_us = time_us(target, || black_box(reparse(&base, &edit, &new_text)));
    let full_parse_us = time_us(target, || {
        black_box(parse_with_declarations_resolved(
            &new_text,
            case.config,
            &declared,
        ))
    });

    let result = CaseResult {
        id: case.id.clone(),
        document: case.document.to_owned(),
        site: site_name,
        bytes: prepared.len(),
        at,
        tier: tier.map(|t| format!("{t:?}")),
        reparse_us,
        full_parse_us,
        speedup: full_parse_us / reparse_us.max(f64::EPSILON),
    };

    println!(
        "  {:<40} {} reparse, {} full, {:>8.1}x  [{}]",
        case.id,
        format_us(reparse_us),
        format_us(full_parse_us),
        result.speedup,
        result.tier.as_deref().unwrap_or("declined"),
    );

    (result, problems)
}

/// Check the measured cases against their contracts, printing every check with
/// its margin so drift is visible well before it fails.
fn check_expectations(cases: &[Case], results: &[CaseResult]) -> Vec<String> {
    let mut checks: Vec<(bool, String)> = Vec::new();

    println!("\nThresholds");
    println!("{}", "=".repeat(78));

    for case in cases {
        let Some(result) = results.iter().find(|r| r.id == case.id) else {
            // A case that vanished is a failure, not a silent no-op: the whole
            // point of the corpus assertion is that a gate must not pass by not
            // measuring.
            checks.push((false, format!("{}: declared but never ran", case.id)));
            continue;
        };

        if let Some(min) = case.expect.min_speedup {
            checks.push((
                result.speedup >= min,
                format!(
                    "{:<40} speedup {:.1}x >= {min:.1}x",
                    case.id, result.speedup
                ),
            ));
        }

        match case.expect.outcome {
            Outcome::Splices(_) => {
                let overhead_us = result.reparse_us - result.full_parse_us;
                let (ceiling, why) = match case.expect.ceiling {
                    Some((ceiling, reason)) => (ceiling, format!(" [{reason}]")),
                    None => (MIN_SPEEDUP_CEILING, String::new()),
                };
                checks.push((
                    result.speedup >= ceiling || overhead_us <= MAX_ABSOLUTE_OVERHEAD_US,
                    format!(
                        "{:<40} no regression: {:.2}x >= {ceiling:.2}x or {overhead_us:+.1} us \
                         <= {MAX_ABSOLUTE_OVERHEAD_US:.0} us{why}",
                        case.id, result.speedup
                    ),
                ));
            }
            Outcome::Declines => {
                let ratio = result.reparse_us / result.full_parse_us.max(f64::EPSILON);
                checks.push((
                    ratio <= MAX_BAIL_RATIO || result.reparse_us <= MAX_ABSOLUTE_OVERHEAD_US,
                    format!(
                        "{:<40} bail {:.1}% <= {:.0}% or {:.1} us <= {MAX_ABSOLUTE_OVERHEAD_US:.0} us",
                        case.id,
                        ratio * 100.0,
                        MAX_BAIL_RATIO * 100.0,
                        result.reparse_us,
                    ),
                ));
            }
        }
    }

    let mut failures = Vec::new();
    for (passed, description) in checks {
        println!("  {} {description}", if passed { "ok  " } else { "FAIL" });
        if !passed {
            failures.push(description);
        }
    }
    failures
}

fn main() {
    println!("badness incremental reparse bench (parser::reparse, timed directly)");

    let target = Duration::from_millis(
        env::var("BADNESS_BENCH_TARGET_MS")
            .ok()
            .and_then(|raw| raw.parse::<u64>().ok())
            .unwrap_or(500),
    );

    let assert_mode = matches!(
        env::var("BADNESS_BENCH_ASSERT").as_deref(),
        Ok("1") | Ok("true")
    );

    // Before measuring anything: the corpus has to be the corpus the floors were
    // calibrated against. Every document but `small.tex` is gitignored and
    // `load_document` skips a missing one, so without this a gate run on a fresh
    // checkout would pass by not measuring exactly the strictest cases.
    if assert_mode {
        let problems = check_corpus();
        if !problems.is_empty() {
            eprintln!("BADNESS_BENCH_ASSERT=1 needs the pinned corpus:");
            for problem in &problems {
                eprintln!("  {problem}");
            }
            eprintln!("Run `task bench:download`.");
            std::process::exit(1);
        }
    }

    let filter = env::var("BADNESS_BENCH_CASE").ok();
    if assert_mode && filter.is_some() {
        eprintln!(
            "BADNESS_BENCH_ASSERT=1 cannot run with BADNESS_BENCH_CASE: a gate that measures \
             a subset passes by not measuring the rest."
        );
        std::process::exit(1);
    }

    let cases: Vec<Case> = cases()
        .into_iter()
        .filter(|case| filter.as_deref().is_none_or(|f| case.id.contains(f)))
        .collect();
    let mut results = Vec::new();
    let mut failures = Vec::new();

    prewarm(target);

    println!("\n{}", "=".repeat(78));
    for case in &cases {
        let Some(text) = load_case_document(case) else {
            println!(
                "  {:<40} {} not found — run `task bench:download`, skipping",
                case.id, case.document
            );
            continue;
        };

        // The site pin, checked before the case is timed. A relocated site, an
        // injection that stopped, and a drifted document all land here rather than
        // as a number nobody can attribute.
        if matches!(case.edit, CaseEdit::Site) {
            let (prepared, at) = prepare(&text, case.site);
            if let Some(problem) = check_site_pin_for_case(case, &prepared, at) {
                failures.push(problem);
                continue;
            }
        }

        let (result, problems) = run_case(case, &text, target);
        failures.extend(problems);
        results.push(result);
    }

    // Written before the verdict: a failing gate is exactly when the numbers are
    // worth keeping.
    if let Ok(path) = env::var("BADNESS_BENCH_OUTPUT_JSON") {
        let report = Report {
            schema_version: 1,
            cases: results.clone(),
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
        failures.extend(check_expectations(&cases, &results));
        if !failures.is_empty() {
            eprintln!("\n{} contract violation(s):", failures.len());
            for failure in &failures {
                eprintln!("  {failure}");
            }
            std::process::exit(1);
        }
        println!("\nall contracts held");
    } else if !failures.is_empty() {
        // Outside the gate these are still real: a tier that stopped answering is
        // not a threshold question.
        println!(
            "\n{} problem(s) found (not fatal without BADNESS_BENCH_ASSERT=1):",
            failures.len()
        );
        for failure in &failures {
            println!("  {failure}");
        }
    }
}
