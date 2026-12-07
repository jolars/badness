//! Measure parsing, formatting an existing CST, and the full formatting
//! pipeline in-process. This isolates per-byte costs from CLI startup.
//!
//! ```bash
//! BADNESS_BENCH_DOC=masters_dissertation.tex BADNESS_BENCH_ITERATIONS=20 \
//!     cargo flamegraph --bench formatting
//! ```
//!
//! - `BADNESS_BENCH_DOC` selects a document under `benches/documents/`.
//! - `BADNESS_BENCH_SCALING` uses synthetic documents of increasing size.
//! - `BADNESS_BENCH_ITERATIONS` sets the iterations for either of those modes.
//! - `BADNESS_BENCH_OUTPUT_JSON` sets the path for a machine-readable report.

use badness_dev::formatter::{FormatStyle, format_node, format_with_style_flavored};
use badness_dev::parser::{LatexFlavor, parse_with_flavor};
use serde::Serialize;
use std::env;
use std::fs;
use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

/// Format flavor/style the CLI uses for a `.tex` document (`format --stdin`):
/// the [`Document`](LatexFlavor::Document) flavor, default style (Reflow wrap).
fn style() -> FormatStyle {
    FormatStyle::default()
}

fn bench_parse(input: &str, iterations: usize) -> Duration {
    let start = Instant::now();
    for _ in 0..iterations {
        black_box(parse_with_flavor(black_box(input), LatexFlavor::Document));
    }
    start.elapsed()
}

fn bench_full(input: &str, iterations: usize) -> Duration {
    let start = Instant::now();
    for _ in 0..iterations {
        let _ = black_box(format_with_style_flavored(
            black_box(input),
            style(),
            LatexFlavor::Document,
        ));
    }
    start.elapsed()
}

/// Format from a pre-built CST: lower -> `Doc` IR -> print, no parse. Mirrors the
/// LSP's reparse-free path ([`format_node`] over the salsa-cached tree).
fn bench_format_only(input: &str, iterations: usize) -> Duration {
    let tree = parse_with_flavor(input, LatexFlavor::Document).syntax();
    let start = Instant::now();
    for _ in 0..iterations {
        let _ = black_box(format_node(black_box(&tree), style()));
    }
    start.elapsed()
}

#[derive(Debug, Serialize)]
struct BenchmarkResult {
    id: String,
    name: String,
    size_bytes: usize,
    line_count: usize,
    iterations: usize,
    full_avg_us: f64,
    parse_avg_us: f64,
    format_avg_us: f64,
    /// Parse's share of the full pipeline, percent.
    parse_pct: f64,
    /// Lower+print's share of the full pipeline, percent.
    format_pct: f64,
    throughput_mb_s: f64,
}

#[derive(Debug, Serialize)]
struct BenchmarkReport {
    schema_version: u32,
    results: Vec<BenchmarkResult>,
}

fn run_benchmark(name: &str, input: &str, iterations: usize) -> Option<BenchmarkResult> {
    println!("\n{}", "=".repeat(64));
    println!("Benchmark: {name}");
    println!("{}", "=".repeat(64));
    println!(
        "Document size: {} bytes, {} lines",
        input.len(),
        input.lines().count()
    );

    // Sanity gate (mirrors compare_format.sh): only documents that format
    // cleanly are benched - the formatter refuses input with parser diagnostics.
    match format_with_style_flavored(input, style(), LatexFlavor::Document) {
        Ok(_) => {}
        Err(e) => {
            println!("⚠️  skipped — badness cannot format it yet ({e})");
            return None;
        }
    }

    // Warmup (allocator, branch predictor) before timing.
    for _ in 0..5 {
        let _ = format_with_style_flavored(input, style(), LatexFlavor::Document);
    }

    let full_avg = bench_full(input, iterations).as_nanos() as f64 / iterations as f64 / 1000.0;
    let parse_avg = bench_parse(input, iterations).as_nanos() as f64 / iterations as f64 / 1000.0;
    let format_avg =
        bench_format_only(input, iterations).as_nanos() as f64 / iterations as f64 / 1000.0;

    let parse_pct = if full_avg > 0.0 {
        parse_avg / full_avg * 100.0
    } else {
        0.0
    };
    let format_pct = if full_avg > 0.0 {
        format_avg / full_avg * 100.0
    } else {
        0.0
    };
    // MB/s = bytes / seconds / 1e6; full_avg is microseconds.
    let throughput_mb_s = if full_avg > 0.0 {
        input.len() as f64 / (full_avg / 1_000_000.0) / 1_000_000.0
    } else {
        0.0
    };

    println!("\n  full (parse+lower+print): {full_avg:>10.2} µs");
    println!("  parse only:               {parse_avg:>10.2} µs  ({parse_pct:.0}% of full)");
    println!("  format only (CST built):  {format_avg:>10.2} µs  ({format_pct:.0}% of full)");
    println!("  throughput (full):        {throughput_mb_s:>10.2} MB/s");

    Some(BenchmarkResult {
        id: name.to_owned(),
        name: name.to_owned(),
        size_bytes: input.len(),
        line_count: input.lines().count(),
        iterations,
        full_avg_us: full_avg,
        parse_avg_us: parse_avg,
        format_avg_us: format_avg,
        parse_pct,
        format_pct,
        throughput_mb_s,
    })
}

fn load_document(name: &str) -> Option<String> {
    fs::read_to_string(Path::new("benches/documents").join(name)).ok()
}

fn paragraph_scaling(iterations: usize) -> Vec<BenchmarkResult> {
    const PARAGRAPH: &str = "A paragraph with some text and $x+y$ in an ordinary environment.\n\n";

    [1_000, 2_000, 4_000, 8_000, 16_000, 32_000]
        .into_iter()
        .map(|count| {
            let mut input = String::from("\\begin{document}\n");
            input.extend(std::iter::repeat_n(PARAGRAPH, count));
            input.push_str("\\end{document}\n");
            run_benchmark(&format!("paragraphs-{count}.tex"), &input, iterations)
                .expect("generated paragraph document must format")
        })
        .collect()
}

/// Measure signature DB initialization before other accesses warm it.
/// The CWL data is built into the binary as a perfect hash map.
fn report_signature_db_init() {
    let start = Instant::now();
    black_box(badness_dev::semantic::signature::builtin());
    let builtin = start.elapsed();
    let start = Instant::now();
    black_box(badness_dev::semantic::signature::cwl());
    let cwl = start.elapsed();
    println!(
        "\none-time signature-DB init (startup floor, paid once per process):\n  \
         builtin (signatures.json):  {:>8.2} µs\n  \
         cwl (static phf map, ~0):   {:>8.2} µs",
        builtin.as_nanos() as f64 / 1000.0,
        cwl.as_nanos() as f64 / 1000.0,
    );
}

fn main() {
    println!("badness formatter micro-benchmarks (in-process, no startup floor)");
    report_signature_db_init();

    let selected_iterations = env::var("BADNESS_BENCH_ITERATIONS")
        .ok()
        .and_then(|raw| raw.parse::<usize>().ok())
        .unwrap_or(10);
    if env::var_os("BADNESS_BENCH_SCALING").is_some() {
        maybe_write_json_report(paragraph_scaling(selected_iterations));
        return;
    }

    let mut results = Vec::new();

    // Single-doc profiling mode: profile exactly the named document, e.g. under
    // `cargo flamegraph --bench formatting`.
    if let Ok(doc_name) = env::var("BADNESS_BENCH_DOC") {
        let doc = load_document(&doc_name).unwrap_or_else(|| {
            panic!("BADNESS_BENCH_DOC '{doc_name}' not found under benches/documents/")
        });
        results.extend(run_benchmark(&doc_name, &doc, selected_iterations));
        maybe_write_json_report(results);
        return;
    }

    // Default corpus: a size gradient. small.tex is committed (zero-network);
    // the larger docs are fetched by benches/documents/download.sh (gitignored)
    // and skipped with a note when absent.
    let small = load_document("small.tex").expect("small.tex not found — it should be committed");
    results.extend(run_benchmark("small.tex (baseline)", &small, 2000));

    for (name, iters) in [
        ("cv.tex", 500),
        ("masters_dissertation.tex", 50),
        ("phd_dissertation.tex", 10),
    ] {
        match load_document(name) {
            Some(doc) => results.extend(run_benchmark(name, &doc, iters)),
            None => println!("\n⚠️  skipping {name} — run benches/documents/download.sh"),
        }
    }

    println!("\n{}", "=".repeat(64));
    println!("Done.");
    maybe_write_json_report(results);
}

fn maybe_write_json_report(results: Vec<BenchmarkResult>) {
    let Ok(path) = env::var("BADNESS_BENCH_OUTPUT_JSON") else {
        return;
    };
    let report = BenchmarkReport {
        schema_version: 1,
        results,
    };
    let json = serde_json::to_string_pretty(&report).expect("serialize benchmark report");
    fs::write(&path, json).unwrap_or_else(|e| panic!("write benchmark report to '{path}': {e}"));
    println!("JSON report written to: {path}");
}
